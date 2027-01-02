// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use std::path::{Path, PathBuf};
use vlie_sync_inputs::build_inputs::resolved;
use vlie_sync_inputs::hashes::{
    DiskBuildDiscoverySource, collect_build_file_hashes, is_build_input, referenced_build_inputs,
};
use vlie_sync_inputs::hashes::{
    build_files_and_inputs_from, digests, referenced_build_inputs_from,
};
use vlie_test_mocks::MemoryWorkspaceSource;
use vlie_test_support as _;

fn write_memory(source: &mut MemoryWorkspaceSource, root: &Path, rel: &str, content: &str) {
    source.file(root.join(rel), content);
}

fn memory_hashes(
    source: &MemoryWorkspaceSource,
    root: &Path,
) -> std::collections::BTreeMap<String, String> {
    digests(&build_files_and_inputs_from(source, root, None).0)
}

fn write(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

#[test]
fn collects_gradle_maven_buildsrc_included_catalogs_and_applied_scripts() {
    let base = std::path::absolute("virtual-hash-test").unwrap();
    let mut source = MemoryWorkspaceSource::new(&base);
    let root = base.join("workspace");
    let external_included = base.join("shared-build");
    source.directory(&root);
    source.directory(&external_included);

    write_memory(
        &mut source,
        &root,
        "settings.gradle.kts",
        r#"
            rootProject.name = "demo"
            includeBuild("../shared-build")
            dependencyResolutionManagement {
                versionCatalogs {
                    create("custom") {
                        from(files("gradle/custom-deps.toml"))
                    }
                }
            }
            "#,
    );
    write_memory(
        &mut source,
        &root,
        "build.gradle.kts",
        r#"
            apply(from = "gradle/common.gradle.kts")
            apply(from = "https://example.com/remote.gradle")
            "#,
    );
    write_memory(
        &mut source,
        &root,
        "gradle/common.gradle.kts",
        r#"apply(from = "$rootDir/gradle/nested.gradle")"#,
    );
    write_memory(
        &mut source,
        &root,
        "gradle/nested.gradle",
        "// transitive script\n",
    );
    write_memory(
        &mut source,
        &root,
        "gradle.properties",
        "org.gradle.jvmargs=-Xmx2g\n",
    );
    write_memory(
        &mut source,
        &root,
        "gradle/libs.versions.toml",
        "[versions]\n",
    );
    write_memory(
        &mut source,
        &root,
        "gradle/custom-deps.toml",
        "[libraries]\n",
    );
    write_memory(
        &mut source,
        &root,
        "gradle/wrapper/gradle-wrapper.properties",
        "distributionUrl=https\\://example/gradle-8.10-bin.zip\n",
    );
    write_memory(
        &mut source,
        &root,
        "app/sub/build.gradle",
        "plugins { id 'java' }\n",
    );
    write_memory(
        &mut source,
        &root,
        "buildSrc/build.gradle.kts",
        "plugins { `kotlin-dsl` }\n",
    );
    write_memory(
        &mut source,
        &root,
        "buildSrc/src/main/kotlin/Conv.kt",
        "class Conv\n",
    );
    // Build outputs inside buildSrc must be excluded.
    write_memory(
        &mut source,
        &root,
        "buildSrc/build/tmp/noise.txt",
        "ignored\n",
    );
    // Maven files and .mvn configs.
    write_memory(
        &mut source,
        &root,
        "pom.xml",
        "<project><parent><relativePath>../parent-pom.xml</relativePath></parent></project>",
    );
    write_memory(
        &mut source,
        &base,
        "parent-pom.xml",
        "<project><parent><relativePath>grandparent</relativePath></parent></project>",
    );
    write_memory(
        &mut source,
        &base,
        "grandparent/pom.xml",
        "<project><parent><relativePath>../parent-pom.xml</relativePath></parent></project>",
    );
    write_memory(&mut source, &root, ".mvn/maven.config", "-T 1C\n");
    write_memory(&mut source, &root, ".mvn/extensions.xml", "<extensions/>\n");
    // External included build files.
    write_memory(
        &mut source,
        &external_included,
        "settings.gradle",
        "rootProject.name = 'shared'\n",
    );
    write_memory(
        &mut source,
        &external_included,
        "build.gradle",
        "plugins { id 'java' }\n",
    );
    // Pruned directories must be excluded.
    write_memory(&mut source, &root, "target/pom.xml", "<project/>");
    write_memory(&mut source, &root, "build/build.gradle", "// output\n");
    write_memory(
        &mut source,
        &root,
        "src/test/resources/fixture/pom.xml",
        "<project/>",
    );
    write_memory(
        &mut source,
        &root,
        "node_modules/pkg/build.gradle",
        "// js\n",
    );

    let hashes = memory_hashes(&source, &root);
    for expected in [
        "settings.gradle.kts",
        "build.gradle.kts",
        "gradle/common.gradle.kts",
        "gradle/nested.gradle",
        "gradle.properties",
        "gradle/libs.versions.toml",
        "gradle/custom-deps.toml",
        "gradle/wrapper/gradle-wrapper.properties",
        "app/sub/build.gradle",
        "buildSrc/build.gradle.kts",
        "buildSrc/src/main/kotlin/Conv.kt",
        "pom.xml",
        ".mvn/maven.config",
        ".mvn/extensions.xml",
    ] {
        assert!(
            hashes.contains_key(expected),
            "missing expected build file `{expected}` in {:?}",
            hashes.keys().collect::<Vec<_>>()
        );
        assert_eq!(hashes[expected].len(), 16, "expected 16-char hex xxHash3");
    }

    // External parent POM and external included build files are hashed too.
    assert!(hashes.keys().any(|k| k.ends_with("/parent-pom.xml")));
    assert!(hashes.keys().any(|k| k.ends_with("/grandparent/pom.xml")));
    assert!(
        hashes
            .keys()
            .any(|k| k.ends_with("/shared-build/settings.gradle"))
    );
    assert!(
        hashes
            .keys()
            .any(|k| k.ends_with("/shared-build/build.gradle"))
    );

    // Pruned outputs and fixture trees are excluded.
    for excluded in [
        "buildSrc/build/tmp/noise.txt",
        "target/pom.xml",
        "build/build.gradle",
        "src/test/resources/fixture/pom.xml",
        "node_modules/pkg/build.gradle",
    ] {
        assert!(
            !hashes.contains_key(excluded),
            "pruned file `{excluded}` must not be hashed"
        );
    }

    // Editing a tracked build file changes its xxHash3 digest.
    let before = hashes["build.gradle.kts"].clone();
    write_memory(
        &mut source,
        &root,
        "build.gradle.kts",
        "apply(from = \"gradle/common.gradle.kts\")\n// edit\n",
    );
    let after = memory_hashes(&source, &root);
    assert_ne!(after["build.gradle.kts"], before);
}

#[cfg(unix)]
#[test]
fn linked_build_inputs_follow_the_filesystem_without_walking_linked_directories() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "shared/properties", "flag=true");
    symlink("shared/properties", root.join("gradle.properties")).unwrap();
    write(root, "build.gradle", "apply from: 'link/../extra.txt'");
    fs::create_dir_all(root.join("shared/sub")).unwrap();
    symlink("shared/sub", root.join("link")).unwrap();
    write(root, "shared/extra.txt", "// applied");
    write(root, "extra.txt", "// unrelated");

    let hashes = collect_build_file_hashes(root, None);
    assert!(hashes.contains_key("shared/properties"), "{hashes:?}");
    assert!(hashes.contains_key("shared/extra.txt"), "{hashes:?}");
    assert!(!hashes.contains_key("extra.txt"), "{hashes:?}");

    let root = resolved(root);
    let mut source = vlie_test_mocks::MemoryWorkspaceSource::new(root.clone());
    source.file(root.join("shared/properties"), "flag=true");
    source.link(
        root.join("gradle.properties"),
        root.join("shared/properties"),
    );
    source.file(root.join("build.gradle"), "apply from: 'link/../extra.txt'");
    source.directory(root.join("shared/sub"));
    source.link(root.join("link"), root.join("shared/sub"));
    source.file(root.join("shared/extra.txt"), "// applied");
    source.file(root.join("extra.txt"), "// unrelated");
    let (observed, _) = vlie_sync_inputs::hashes::build_files_and_inputs_from(&source, &root, None);
    assert_eq!(vlie_sync_inputs::hashes::digests(&observed), hashes);
}

#[test]
fn cyclic_apply_from_scripts_terminate_cleanly() {
    let root = std::path::absolute("virtual-hash-test").unwrap();
    let mut source = MemoryWorkspaceSource::new(&root);
    write_memory(
        &mut source,
        &root,
        "build.gradle",
        "apply from: 'a.gradle'\n",
    );
    write_memory(&mut source, &root, "a.gradle", "apply from: 'b.gradle'\n");
    write_memory(&mut source, &root, "b.gradle", "apply from: 'a.gradle'\n");

    let hashes = memory_hashes(&source, &root);
    assert!(hashes.contains_key("build.gradle"));
    assert!(hashes.contains_key("a.gradle"));
    assert!(hashes.contains_key("b.gradle"));
}

#[test]
fn unreferenced_nested_vcs_clone_is_pruned_from_outer_build_file_hashes() {
    let root = std::path::absolute("virtual-hash-test").unwrap();
    let mut source = MemoryWorkspaceSource::new(&root);
    write_memory(
        &mut source,
        &root,
        "settings.gradle.kts",
        "rootProject.name = \"app\"\n",
    );
    write_memory(&mut source, &root, "build.gradle.kts", "plugins { java }\n");

    let before = memory_hashes(&source, &root);

    // Clone an unreferenced Maven repository (with `.git` directory or
    // gitfile) inside the workspace: outer build-file hashes must not include it.
    write_memory(
        &mut source,
        &root,
        "cloned-maven/.git/HEAD",
        "ref: refs/heads/main\n",
    );
    write_memory(&mut source, &root, "cloned-maven/pom.xml", "<project/>");
    write_memory(
        &mut source,
        &root,
        "submodule-clone/.git",
        "gitdir: ../.git/modules/s\n",
    );
    write_memory(
        &mut source,
        &root,
        "submodule-clone/build.gradle.kts",
        "plugins { java }\n",
    );

    let after = memory_hashes(&source, &root);
    assert_eq!(after, before);
}

/// The files `keys` names that the collector hashes under `root`.
fn hashed_from<'a>(source: &MemoryWorkspaceSource, root: &Path, keys: &[&'a str]) -> Vec<&'a str> {
    let hashes = memory_hashes(source, root);
    keys.iter()
        .copied()
        .filter(|key| hashes.contains_key(*key))
        .collect()
}

/// REQ-0678, REQ-1132: every file a build tool reads by its name is hashed,
/// and what asks by the path alone, the worktree delta and the watchers,
/// agrees with the hashes about it.
#[test]
fn every_input_with_a_known_name_is_hashed_and_recognized() {
    for pattern in vlie_sync_inputs::BuildInputs::name_patterns() {
        let name = pattern.replace('*', "x");
        let root = std::path::absolute("virtual-hash-test").unwrap();
        let mut source = MemoryWorkspaceSource::new(&root);
        let nested = format!("app/{name}");
        write_memory(&mut source, &root, &name, "<project/>");
        write_memory(&mut source, &root, &nested, "<project/>");

        let (hashes, inputs) = build_files_and_inputs_from(&source, &root, None);
        for input in [&name, &nested] {
            assert!(hashes.contains_key(input), "{input}: {hashes:?}");
            assert!(is_build_input(Path::new(input)), "{input}");
            assert!(
                inputs.affected_by_from(&source, &root.join(input)),
                "{input}"
            );
        }
        let added = format!("later/{name}");
        assert!(
            inputs.affected_by_from(&source, &root.join(&added)),
            "{added}"
        );
    }
    let root = std::path::absolute("virtual-hash-test").unwrap();
    let mut source = MemoryWorkspaceSource::new(&root);
    let others = [
        ".mvn/timing.properties",
        "gradle/notes.txt",
        "libs.versions.toml",
        "package-lock.json",
    ];
    for other in others {
        write_memory(&mut source, &root, other, "\n");
        assert!(!is_build_input(Path::new(other)), "{other}");
    }
    assert!(hashed_from(&source, &root, &others).is_empty());
}

/// REQ-0678: a source directory holds packages, so one named as an output
/// directory is hashed below `src` of `buildSrc`, and an output isn't.
#[test]
fn a_buildsrc_package_named_like_an_output_directory_is_hashed() {
    let root = std::path::absolute("virtual-hash-test").unwrap();
    let mut source = MemoryWorkspaceSource::new(&root);
    let sources = [
        "buildSrc/src/main/java/org/acme/build/Conventions.java",
        "buildSrc/plugins/src/main/kotlin/target/Conventions.kt",
        "app/buildSrc/src/main/groovy/out/Conventions.groovy",
    ];
    let outputs = [
        "buildSrc/build/libs/buildSrc.jar",
        "buildSrc/plugins/build/classes/Conventions.class",
        "buildSrc/.gradle/checksums.bin",
    ];
    for file in sources.iter().chain(&outputs) {
        write_memory(&mut source, &root, file, "1");
    }
    assert_eq!(hashed_from(&source, &root, &sources), sources);
    assert!(hashed_from(&source, &root, &outputs).is_empty());

    let (_, inputs) = build_files_and_inputs_from(&source, &root, None);
    for file in sources {
        assert!(is_build_input(Path::new(file)), "{file}");
        let sibling = root.join(file).with_file_name("Added.java");
        assert!(inputs.affected_by_from(&source, &sibling), "{file}");
    }
    for file in outputs {
        assert!(!is_build_input(Path::new(file)), "{file}");
        assert!(
            !inputs.affected_by_from(&source, &root.join(file)),
            "{file}"
        );
    }
}

/// REQ-0678: an included build that builds plugins decides the model with
/// its sources, as `buildSrc` does, and one that builds a library doesn't.
#[test]
fn the_sources_of_an_included_plugin_project_are_hashed() {
    let root = std::path::absolute("virtual-hash-test").unwrap();
    let mut source = MemoryWorkspaceSource::new(&root);
    write_memory(
        &mut source,
        &root,
        "settings.gradle.kts",
        "pluginManagement { includeBuild(\"build-logic\") }\nincludeBuild(\"library\")\n",
    );
    write_memory(&mut source, &root, "build-logic/settings.gradle.kts", "");
    write_memory(
        &mut source,
        &root,
        "build-logic/convention/build.gradle.kts",
        "plugins { `kotlin-dsl` }\n",
    );
    write_memory(&mut source, &root, "library/settings.gradle.kts", "");
    write_memory(
        &mut source,
        &root,
        "library/build.gradle.kts",
        "plugins { `java-library` }\n",
    );
    // The workspace's own plugin project decides nothing in its own build.
    write_memory(
        &mut source,
        &root,
        "own/build.gradle",
        "plugins { id 'java-gradle-plugin' }\n",
    );
    let sources = [
        "build-logic/convention/src/main/kotlin/java-conventions.gradle.kts",
        "build-logic/convention/src/main/kotlin/build/Conventions.kt",
    ];
    let others = [
        "build-logic/convention/src/test/kotlin/ConventionsTest.kt",
        "build-logic/convention/build/classes/Conventions.class",
        "library/src/main/java/Library.java",
        "own/src/main/java/Own.java",
    ];
    for file in sources.iter().chain(&others) {
        write_memory(&mut source, &root, file, "1");
    }
    assert_eq!(hashed_from(&source, &root, &sources), sources);
    assert!(hashed_from(&source, &root, &others).is_empty());

    let (_, inputs) = build_files_and_inputs_from(&source, &root, None);
    let added = "build-logic/convention/src/main/resources/added.txt";
    assert!(inputs.affected_by_from(&source, &root.join(added)));
    // A plugin project without a source yet gets its first one.
    write_memory(
        &mut source,
        &root,
        "build-logic/empty/build.gradle",
        "plugins { id 'org.gradle.java-gradle-plugin' }\n",
    );
    let (_, inputs) = build_files_and_inputs_from(&source, &root, None);
    let first = "build-logic/empty/src/main/java/First.java";
    assert!(inputs.affected_by_from(&source, &root.join(first)));
    for other in others {
        assert!(
            !inputs.affected_by_from(&source, &root.join(other)),
            "{other}"
        );
    }
}

/// REQ-0678: the text of a POM in another encoding, or with a document type,
/// still names its parent.
#[test]
fn a_pom_that_is_not_utf_8_still_names_its_parent() {
    let base = std::path::absolute("virtual-hash-test").unwrap();
    let mut source = MemoryWorkspaceSource::new(&base);
    let root = base.join("app");
    write_memory(&mut source, &base, "company.xml", "<project/>");
    write_memory(&mut source, &base, "team.xml", "<project/>");
    source.directory(root.join("docs"));
    source.file(
        root.join("pom.xml"),
        b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>\n<project><!-- caf\xe9 -->\
          <parent><relativePath>../company.xml</relativePath></parent></project>",
    );
    write_memory(
        &mut source,
        &root,
        "docs/pom.xml",
        "<!DOCTYPE project [<!ENTITY team \"1\">]>\
         <project><parent><relativePath>../../team.xml</relativePath></parent></project>",
    );
    let hashes = memory_hashes(&source, &root);
    for parent in ["/company.xml", "/team.xml"] {
        assert!(hashes.keys().any(|key| key.ends_with(parent)), "{hashes:?}");
    }
}

/// REQ-0678: Maven reads the nearest `.mvn` above the directory it runs in,
/// the settings files its options name, and modules named by their POM file.
#[test]
fn maven_files_above_the_root_and_named_by_options_are_hashed() {
    let base = std::path::absolute("virtual-hash-test").unwrap();
    let mut source = MemoryWorkspaceSource::new(&base);
    let root = base.join("services/app");
    write_memory(
        &mut source,
        &base,
        ".mvn/maven.config",
        "-s\ncompany-settings.xml\n",
    );
    write_memory(&mut source, &root, "company-settings.xml", "<settings/>");
    write_memory(
        &mut source,
        &root,
        "pom.xml",
        "<project><modules><module>core/pom-17.xml</module></modules></project>",
    );
    write_memory(&mut source, &root, "core/pom-17.xml", "<project/>");
    let named = ["company-settings.xml", "core/pom-17.xml"];
    assert_eq!(hashed_from(&source, &root, &named), named);
    let options = |source: &MemoryWorkspaceSource, root: &Path| {
        memory_hashes(source, root)
            .into_iter()
            .find(|(key, _)| key.ends_with("/.mvn/maven.config"))
    };
    let before = options(&source, &root).expect("the options above the root are hashed");
    write_memory(&mut source, &base, ".mvn/maven.config", "-Pci\n");
    assert_ne!(options(&source, &root), Some(before));

    // A nearer `.mvn` is the one Maven reads.
    write_memory(&mut source, &root, ".mvn/jvm.config", "-Dcompany=1\n");
    assert_eq!(options(&source, &root), None);
}

/// REQ-0678: Maven reads the `.mvn` nearest to the directory it runs in, not
/// that of a parent POM, and for a build below the root the search goes on
/// above it.
#[test]
fn only_the_nearest_maven_options_are_hashed() {
    let base = std::path::absolute("virtual-hash-test").unwrap();
    let mut source = MemoryWorkspaceSource::new(&base);
    write_memory(&mut source, &base, "company/pom.xml", "<project/>");
    write_memory(
        &mut source,
        &base,
        "company/.mvn/maven.config",
        "-Pcompany\n",
    );
    write_memory(&mut source, &base, ".mvn/maven.config", "-Pteam\n");
    let options = |source: &MemoryWorkspaceSource, root: &Path| -> Vec<String> {
        memory_hashes(source, root)
            .into_keys()
            .filter(|key| key.ends_with(".mvn/maven.config"))
            .collect()
    };
    let team = base
        .join(".mvn/maven.config")
        .to_string_lossy()
        .replace('\\', "/");
    let child =
        "<project><parent><relativePath>../company/pom.xml</relativePath></parent></project>";

    let app = base.join("app");
    write_memory(&mut source, &app, "pom.xml", child);
    assert_eq!(options(&source, &app), [team.as_str()]);
    write_memory(&mut source, &app, ".mvn/maven.config", "-Papp\n");
    assert_eq!(options(&source, &app), [".mvn/maven.config"]);

    let mixed = base.join("mixed");
    write_memory(&mut source, &mixed, "settings.gradle", "");
    assert!(options(&source, &mixed).is_empty());
    write_memory(&mut source, &mixed, "tools/pom.xml", "<project/>");
    assert_eq!(options(&source, &mixed), [team.as_str()]);
}

/// REQ-0678: the options files a `.bazelrc` imports are hashed, whatever
/// their names are, and one that isn't there yet is watched.
#[test]
fn the_option_files_a_bazelrc_imports_are_hashed() {
    let root = std::path::absolute("virtual-hash-test").unwrap();
    let mut source = MemoryWorkspaceSource::new(&root);
    write_memory(&mut source, &root, "MODULE.bazel", "");
    write_memory(
        &mut source,
        &root,
        ".bazelrc",
        "# import %workspace%/none.rc\nimport %workspace%/tools/ci.rc\n",
    );
    write_memory(
        &mut source,
        &root,
        "tools/ci.rc",
        "try-import %workspace%/tools/user.rc\n",
    );
    write_memory(&mut source, &root, "none.rc", "");
    assert_eq!(
        hashed_from(&source, &root, &["tools/ci.rc", "none.rc"]),
        ["tools/ci.rc"]
    );
    let (_, inputs) = build_files_and_inputs_from(&source, &root, None);
    assert!(inputs.affected_by_from(&source, &root.join("tools/user.rc")));
}

/// REQ-0678: a script applied through a variable of the build is hashed
/// where the walk doesn't reach it, below `src`.
#[test]
fn a_script_applied_through_the_root_directory_is_hashed() {
    let root = std::path::absolute("virtual-hash-test").unwrap();
    let mut source = MemoryWorkspaceSource::new(&root);
    write_memory(
        &mut source,
        &root,
        "app/build.gradle",
        "apply from: \"${project.rootDir}/src/build/publish.gradle\"\n",
    );
    write_memory(
        &mut source,
        &root,
        "src/build/publish.gradle",
        "// applied\n",
    );
    let script = ["src/build/publish.gradle"];
    assert_eq!(hashed_from(&source, &root, &script), script);
}

#[test]
fn referenced_build_inputs_normalizes_parent_references_for_existing_and_missing_files() {
    let root = std::path::absolute("virtual-hash-test").unwrap();
    let mut source = MemoryWorkspaceSource::new(&root);
    write_memory(
        &mut source,
        &root,
        "app/build.gradle",
        "apply from: '../scripts/shared.conf'\napply from: '../scripts/missing.conf'\n",
    );
    write_memory(&mut source, &root, "scripts/shared.conf", "a=1\n");

    let mut found = referenced_build_inputs_from(&source, &root, [Path::new("app/build.gradle")]);
    found.sort();
    assert_eq!(
        found,
        vec![
            PathBuf::from("app/build.gradle"),
            PathBuf::from("scripts/missing.conf"),
            PathBuf::from("scripts/shared.conf"),
        ]
    );
}

#[cfg(unix)]
#[test]
fn referenced_build_inputs_preserve_symlink_aliases_and_watch_removal() {
    let dir = tempfile::tempdir().unwrap();
    let root = resolved(dir.path());
    write(
        &root,
        "build.gradle",
        "apply from: 'link/input.txt'\napply from: 'link/../extra.txt'\n",
    );
    write(&root, "shared/sub/input.txt", "// applied\n");
    write(&root, "shared/extra.txt", "// applied\n");
    std::os::unix::fs::symlink("shared/sub", root.join("link")).unwrap();

    let found = referenced_build_inputs(&root, [Path::new("build.gradle")]);
    assert_eq!(
        found,
        vec![
            PathBuf::from("build.gradle"),
            PathBuf::from("link/input.txt"),
            PathBuf::from("shared/extra.txt"),
            PathBuf::from("shared/sub/input.txt"),
        ]
    );

    // The parent traversal alone still watches the directory link it uses.
    write(&root, "build.gradle", "apply from: 'link/../extra.txt'\n");
    let (_, inputs) = build_files_and_inputs_from(&DiskBuildDiscoverySource, &root, None);
    fs::remove_file(root.join("link")).unwrap();
    assert!(inputs.affected_by(&root.join("link")));
}

#[path = "contracts/hashes.rs"]
mod discovery_contracts;
#[path = "contracts/references.rs"]
mod reference_contracts;

#[test]
fn discovery_port_follows_gradle_cycles_included_plugins_and_missing_inputs() {
    use vlie_sync_inputs::hashes::{build_files_and_inputs_from, digests};
    use vlie_test_mocks::MemoryWorkspaceSource;
    let root = std::path::absolute("virtual-gradle-inputs").unwrap();
    let mut source = MemoryWorkspaceSource::new(root.clone());
    for (name, text) in [
        (
            "settings.gradle.kts",
            "includeBuild(\"build-logic\")\nincludeBuild(\"missing-build\")",
        ),
        ("build.gradle", "apply from: 'src/scripts/a.conf'"),
        ("src/scripts/a.conf", "apply from: 'b.conf'"),
        (
            "src/scripts/b.conf",
            "apply from: 'a.conf'\napply from: 'later.conf'",
        ),
        ("build-logic/settings.gradle", ""),
        (
            "build-logic/plugin/build.gradle",
            "plugins { id 'java-gradle-plugin' }",
        ),
        (
            "build-logic/plugin/src/main/kotlin/build/Plugin.kt",
            "class Plugin",
        ),
        ("build-logic/plugin/src/test/kotlin/Noise.kt", "class Noise"),
        ("src/test/fixture/pom.xml", "<project/>"),
        ("nested/.git", "gitdir: repo"),
        ("nested/build.gradle", ""),
        ("buildSrc/src/main/java/Own.java", "class Own {}"),
        ("buildSrc/build/noise.txt", "noise"),
        (
            ".vlie.toml",
            "[sync.gradle]\ninit_scripts = ['init/custom.conf']",
        ),
        ("init/custom.conf", "custom"),
    ] {
        source.file(root.join(name), text);
    }
    let (states, inputs) = build_files_and_inputs_from(&source, &root, None);
    let keys = digests(&states).into_keys().collect::<Vec<_>>();
    assert_eq!(
        keys,
        [
            ".vlie.toml",
            "build-logic/plugin/build.gradle",
            "build-logic/plugin/src/main/kotlin/build/Plugin.kt",
            "build-logic/settings.gradle",
            "build.gradle",
            "buildSrc/src/main/java/Own.java",
            "init/custom.conf",
            "settings.gradle.kts",
            "src/scripts/a.conf",
            "src/scripts/b.conf"
        ]
    );
    assert!(inputs.contains_file(&root.join("src/scripts/later.conf")));
    assert!(inputs.contains_file(&root.join("missing-build")));
    assert!(inputs.contains_file(&root.join(".vlie/project.json")));
    assert!(
        inputs
            .plugin_trees()
            .any(|tree| tree == root.join("build-logic/plugin/src/main"))
    );
}

#[test]
fn discovery_port_keeps_distinct_file_states_and_references_outside_the_root() {
    use vlie_sync_inputs::hashes::{build_files_and_inputs_from, holds_unreadable};
    use vlie_sync_inputs::input_hash::BuildInput;
    use vlie_test_mocks::MemoryWorkspaceSource;
    let base = std::path::absolute("virtual-maven-inputs").unwrap();
    let root = base.join("service");
    let mut source = MemoryWorkspaceSource::new(root.clone());
    source.file(root.join("pom.xml"), "<project><parent><relativePath>../parent.xml</relativePath></parent><modules><module>missing.xml</module><module>module</module></modules></project>");
    source.file(
        base.join("parent.xml"),
        "<project><modules><module>service/pom.xml</module></modules></project>",
    );
    source.file(root.join("module/pom.xml"), "<project/>");
    source.file(base.join(".mvn/maven.config"), "--settings settings.xml");
    source.file(root.join("settings.xml"), "<settings/>");
    source.unreadable(root.join("gradle.properties"));
    source.special(root.join("build.gradle"));
    source.link(root.join("gradle.lockfile"), root.join("gradle.lockfile"));
    let (states, inputs) = build_files_and_inputs_from(&source, &root, None);
    assert_eq!(states["gradle.properties"], BuildInput::Unreadable);
    assert_eq!(states["gradle.lockfile"], BuildInput::Unreadable);
    assert_eq!(states["build.gradle"], BuildInput::NotRegular);
    assert!(holds_unreadable(&states));
    for key in ["pom.xml", "module/pom.xml", "settings.xml"] {
        assert!(matches!(states[key], BuildInput::Regular(_)));
    }
    assert!(states.keys().any(|key| key.ends_with("/parent.xml")));
    assert!(states.keys().any(|key| key.ends_with("/.mvn/maven.config")));
    assert!(inputs.contains_file(&root.join("missing.xml")));
    assert!(!states.contains_key("missing.xml"));
    assert!(inputs.contains_file(&root.join("gradle.lockfile")));
}

#[test]
fn discovery_port_follows_bazel_imports_and_only_named_references_without_a_walk() {
    use vlie_sync_inputs::hashes::{build_files_and_inputs_from, referenced_build_inputs_from};
    use vlie_test_mocks::MemoryWorkspaceSource;
    let root = std::path::absolute("virtual-bazel-inputs").unwrap();
    let mut source = MemoryWorkspaceSource::new(root.clone());
    source.file(root.join("MODULE.bazel"), "");
    source.file(root.join(".bazelrc"), "import %workspace%/tools/local.opts");
    source.file(
        root.join("tools/local.opts"),
        "try-import %workspace%/tools/missing.opts\nimport %workspace%/.bazelrc",
    );
    source.file(root.join("src/build/BUILD"), "java_library(name = 'lib')");
    source.file(root.join(".git/BUILD"), "ignored");
    let (states, inputs) = build_files_and_inputs_from(&source, &root, None);
    assert!(states.contains_key("src/build/BUILD"));
    assert!(states.contains_key("tools/local.opts"));
    assert!(!states.contains_key(".git/BUILD"));
    assert!(inputs.contains_file(&root.join("tools/missing.opts")));
    assert_eq!(
        referenced_build_inputs_from(&source, &root, [Path::new(".bazelrc")]),
        [
            PathBuf::from(".bazelrc"),
            PathBuf::from("tools/local.opts"),
            PathBuf::from("tools/missing.opts")
        ]
    );
}

#[test]
fn disk_and_memory_discovery_agree_on_hash_states_and_watch_paths() {
    use vlie_sync_inputs::hashes::build_files_and_inputs_from;
    use vlie_test_mocks::MemoryWorkspaceSource;
    let dir = tempfile::tempdir().unwrap();
    let root = resolved(dir.path());
    let mut source = MemoryWorkspaceSource::new(root.clone());
    for (name, text) in [
        (".vlie.toml", "[sync]\noffline = true"),
        (
            "build.gradle",
            "apply from: 'scripts/existing.conf'\napply from: 'scripts/missing.conf'",
        ),
        ("scripts/existing.conf", "contents"),
        ("src/test/fixture/pom.xml", "<project/>"),
        ("buildSrc/src/main/kotlin/build/Plugin.kt", "class Plugin"),
        ("nested/.git", "gitdir: elsewhere"),
        ("nested/pom.xml", "<project/>"),
    ] {
        write(&root, name, text);
        source.file(root.join(name), text);
    }
    let disk = build_files_and_inputs_from(&DiskBuildDiscoverySource, &root, None);
    let memory = build_files_and_inputs_from(&source, &root, None);
    assert_eq!(disk, memory);
    assert!(memory.1.contains_file(&root.join("scripts/missing.conf")));
}

#[test]
fn discovery_walk_contract_holds_for_root_entries_and_directory_links() {
    use vlie_sync_inputs::hashes::BuildDiscoverySource;

    let dir = tempfile::tempdir().unwrap();
    let root = resolved(dir.path());
    let mut memory = MemoryWorkspaceSource::new(&root);
    for path in ["tree/a.txt", "tree/skip/b.txt", "tree/z/child.txt"] {
        write(&root, path, "data");
        memory.file(root.join(path), "data");
    }
    let paths = |source: &dyn BuildDiscoverySource, start: &Path| {
        let mut visited = Vec::new();
        source.walk(start, &|path| !path.ends_with("skip"), &mut |path| {
            visited.push(path.to_path_buf());
        });
        visited
    };
    for source in [
        &memory as &dyn BuildDiscoverySource,
        &DiskBuildDiscoverySource,
    ] {
        assert_eq!(
            paths(source, &root.join("tree/a.txt")),
            [root.join("tree/a.txt")]
        );
        assert!(paths(source, &root.join("absent")).is_empty());
        assert_eq!(
            paths(source, &root.join("tree")),
            [root.join("tree/a.txt"), root.join("tree/z/child.txt")]
        );
    }
    #[cfg(unix)]
    {
        for (link, target) in [
            ("tree/dir-link", "z"),
            ("root-alias", "tree"),
            ("dangling", "absent"),
        ] {
            std::os::unix::fs::symlink(target, root.join(link)).unwrap();
            memory.link(root.join(link), target);
        }
        for source in [
            &memory as &dyn BuildDiscoverySource,
            &DiskBuildDiscoverySource,
        ] {
            assert_eq!(
                paths(source, &root.join("root-alias")),
                [
                    root.join("root-alias"),
                    root.join("root-alias/a.txt"),
                    root.join("root-alias/dir-link"),
                    root.join("root-alias/z/child.txt"),
                ]
            );
            assert!(paths(source, &root.join("dangling")).is_empty());
        }
    }
}
