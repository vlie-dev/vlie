// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use super::*;

fn write(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

#[test]
fn collects_gradle_maven_buildsrc_included_catalogs_and_applied_scripts() {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("workspace");
    let external_included = base.path().join("shared-build");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&external_included).unwrap();

    write(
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
    write(
        &root,
        "build.gradle.kts",
        r#"
            apply(from = "gradle/common.gradle.kts")
            apply(from = "https://example.com/remote.gradle")
            "#,
    );
    write(
        &root,
        "gradle/common.gradle.kts",
        r#"apply(from = "$rootDir/gradle/nested.gradle")"#,
    );
    write(&root, "gradle/nested.gradle", "// transitive script\n");
    write(&root, "gradle.properties", "org.gradle.jvmargs=-Xmx2g\n");
    write(&root, "gradle/libs.versions.toml", "[versions]\n");
    write(&root, "gradle/custom-deps.toml", "[libraries]\n");
    write(
        &root,
        "gradle/wrapper/gradle-wrapper.properties",
        "distributionUrl=https\\://example/gradle-8.10-bin.zip\n",
    );
    write(&root, "app/sub/build.gradle", "plugins { id 'java' }\n");
    write(
        &root,
        "buildSrc/build.gradle.kts",
        "plugins { `kotlin-dsl` }\n",
    );
    write(&root, "buildSrc/src/main/kotlin/Conv.kt", "class Conv\n");
    // Build outputs inside buildSrc must be excluded.
    write(&root, "buildSrc/build/tmp/noise.txt", "ignored\n");
    // Maven files and .mvn configs.
    write(
        &root,
        "pom.xml",
        "<project><parent><relativePath>../parent-pom.xml</relativePath></parent></project>",
    );
    write(
        base.path(),
        "parent-pom.xml",
        "<project><parent><relativePath>grandparent</relativePath></parent></project>",
    );
    write(
        base.path(),
        "grandparent/pom.xml",
        "<project><parent><relativePath>../parent-pom.xml</relativePath></parent></project>",
    );
    write(&root, ".mvn/maven.config", "-T 1C\n");
    write(&root, ".mvn/extensions.xml", "<extensions/>\n");
    // External included build files.
    write(
        &external_included,
        "settings.gradle",
        "rootProject.name = 'shared'\n",
    );
    write(
        &external_included,
        "build.gradle",
        "plugins { id 'java' }\n",
    );
    // Pruned directories must be excluded.
    write(&root, "target/pom.xml", "<project/>");
    write(&root, "build/build.gradle", "// output\n");
    write(&root, "src/test/resources/fixture/pom.xml", "<project/>");
    write(&root, "node_modules/pkg/build.gradle", "// js\n");

    let hashes = collect_build_file_hashes(&root, None);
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
    write(
        &root,
        "build.gradle.kts",
        "apply(from = \"gradle/common.gradle.kts\")\n// edit\n",
    );
    let after = collect_build_file_hashes(&root, None);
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
}

#[test]
fn cyclic_apply_from_scripts_terminate_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "build.gradle", "apply from: 'a.gradle'\n");
    write(dir.path(), "a.gradle", "apply from: 'b.gradle'\n");
    write(dir.path(), "b.gradle", "apply from: 'a.gradle'\n");

    let hashes = collect_build_file_hashes(dir.path(), None);
    assert!(hashes.contains_key("build.gradle"));
    assert!(hashes.contains_key("a.gradle"));
    assert!(hashes.contains_key("b.gradle"));
}

#[test]
fn unreferenced_nested_vcs_clone_is_pruned_from_outer_build_file_hashes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "settings.gradle.kts", "rootProject.name = \"app\"\n");
    write(root, "build.gradle.kts", "plugins { java }\n");

    let before = collect_build_file_hashes(root, None);

    // Clone an unreferenced Maven repository (with `.git` directory or
    // gitfile) inside the workspace: outer build-file hashes must not include it.
    write(root, "cloned-maven/.git/HEAD", "ref: refs/heads/main\n");
    write(root, "cloned-maven/pom.xml", "<project/>");
    write(root, "submodule-clone/.git", "gitdir: ../.git/modules/s\n");
    write(
        root,
        "submodule-clone/build.gradle.kts",
        "plugins { java }\n",
    );

    let after = collect_build_file_hashes(root, None);
    assert_eq!(after, before);
}

/// The files `keys` names that the collector hashes under `root`.
fn hashed<'a>(root: &Path, keys: &[&'a str]) -> Vec<&'a str> {
    let hashes = collect_build_file_hashes(root, None);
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
    for pattern in BUILD_INPUT_PATTERNS {
        let name = pattern.replace('*', "x");
        let dir = tempfile::tempdir().unwrap();
        let root = resolved(dir.path());
        let nested = format!("app/{name}");
        write(&root, &name, "<project/>");
        write(&root, &nested, "<project/>");

        let (hashes, inputs) = build_files_and_inputs(&root, None);
        for input in [&name, &nested] {
            assert!(hashes.contains_key(input), "{input}: {hashes:?}");
            assert!(is_build_input(Path::new(input)), "{input}");
            assert!(inputs.affected_by(&root.join(input)), "{input}");
        }
        let added = format!("later/{name}");
        assert!(inputs.affected_by(&root.join(&added)), "{added}");
    }
    let dir = tempfile::tempdir().unwrap();
    let others = [
        ".mvn/timing.properties",
        "gradle/notes.txt",
        "libs.versions.toml",
        "package-lock.json",
    ];
    for other in others {
        write(dir.path(), other, "\n");
        assert!(!is_build_input(Path::new(other)), "{other}");
    }
    assert!(hashed(dir.path(), &others).is_empty());
}

/// REQ-0678: a source directory holds packages, so one named as an output
/// directory is hashed below `src` of `buildSrc`, and an output isn't.
#[test]
fn a_buildsrc_package_named_like_an_output_directory_is_hashed() {
    let dir = tempfile::tempdir().unwrap();
    let root = resolved(dir.path());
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
        write(&root, file, "1");
    }
    assert_eq!(hashed(&root, &sources), sources);
    assert!(hashed(&root, &outputs).is_empty());

    let (_, inputs) = build_files_and_inputs(&root, None);
    for file in sources {
        assert!(is_build_input(Path::new(file)), "{file}");
        let sibling = root.join(file).with_file_name("Added.java");
        assert!(inputs.affected_by(&sibling), "{file}");
    }
    for file in outputs {
        assert!(!is_build_input(Path::new(file)), "{file}");
        assert!(!inputs.affected_by(&root.join(file)), "{file}");
    }
}

/// REQ-0678: an included build that builds plugins decides the model with
/// its sources, as `buildSrc` does, and one that builds a library doesn't.
#[test]
fn the_sources_of_an_included_plugin_project_are_hashed() {
    let dir = tempfile::tempdir().unwrap();
    let root = resolved(dir.path());
    write(
        &root,
        "settings.gradle.kts",
        "pluginManagement { includeBuild(\"build-logic\") }\nincludeBuild(\"library\")\n",
    );
    write(&root, "build-logic/settings.gradle.kts", "");
    write(
        &root,
        "build-logic/convention/build.gradle.kts",
        "plugins { `kotlin-dsl` }\n",
    );
    write(&root, "library/settings.gradle.kts", "");
    write(
        &root,
        "library/build.gradle.kts",
        "plugins { `java-library` }\n",
    );
    // The workspace's own plugin project decides nothing in its own build.
    write(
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
        write(&root, file, "1");
    }
    assert_eq!(hashed(&root, &sources), sources);
    assert!(hashed(&root, &others).is_empty());

    let (_, inputs) = build_files_and_inputs(&root, None);
    let added = "build-logic/convention/src/main/resources/added.txt";
    assert!(inputs.affected_by(&root.join(added)));
    // A plugin project without a source yet gets its first one.
    write(
        &root,
        "build-logic/empty/build.gradle",
        "plugins { id 'org.gradle.java-gradle-plugin' }\n",
    );
    let (_, inputs) = build_files_and_inputs(&root, None);
    let first = "build-logic/empty/src/main/java/First.java";
    assert!(inputs.affected_by(&root.join(first)));
    for other in others {
        assert!(!inputs.affected_by(&root.join(other)), "{other}");
    }
}

/// REQ-0678: the text of a POM in another encoding, or with a document type,
/// still names its parent.
#[test]
fn a_pom_that_is_not_utf_8_still_names_its_parent() {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("app");
    write(base.path(), "company.xml", "<project/>");
    write(base.path(), "team.xml", "<project/>");
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::write(
        root.join("pom.xml"),
        b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>\n<project><!-- caf\xe9 -->\
          <parent><relativePath>../company.xml</relativePath></parent></project>",
    )
    .unwrap();
    write(
        &root,
        "docs/pom.xml",
        "<!DOCTYPE project [<!ENTITY team \"1\">]>\
         <project><parent><relativePath>../../team.xml</relativePath></parent></project>",
    );
    let hashes = collect_build_file_hashes(&root, None);
    for parent in ["/company.xml", "/team.xml"] {
        assert!(hashes.keys().any(|key| key.ends_with(parent)), "{hashes:?}");
    }
}

/// REQ-0678: Maven reads the nearest `.mvn` above the directory it runs in,
/// the settings files its options name, and modules named by their POM file.
#[test]
fn maven_files_above_the_root_and_named_by_options_are_hashed() {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("services/app");
    write(
        base.path(),
        ".mvn/maven.config",
        "-s\ncompany-settings.xml\n",
    );
    write(&root, "company-settings.xml", "<settings/>");
    write(
        &root,
        "pom.xml",
        "<project><modules><module>core/pom-17.xml</module></modules></project>",
    );
    write(&root, "core/pom-17.xml", "<project/>");
    let named = ["company-settings.xml", "core/pom-17.xml"];
    assert_eq!(hashed(&root, &named), named);
    let options = |root: &Path| {
        collect_build_file_hashes(root, None)
            .into_iter()
            .find(|(key, _)| key.ends_with("/.mvn/maven.config"))
    };
    let before = options(&root).expect("the options above the root are hashed");
    write(base.path(), ".mvn/maven.config", "-Pci\n");
    assert_ne!(options(&root), Some(before));

    // A nearer `.mvn` is the one Maven reads.
    write(&root, ".mvn/jvm.config", "-Dcompany=1\n");
    assert_eq!(options(&root), None);
}

/// REQ-0678: Maven reads the `.mvn` nearest to the directory it runs in, not
/// that of a parent POM, and for a build below the root the search goes on
/// above it.
#[test]
fn only_the_nearest_maven_options_are_hashed() {
    let base = tempfile::tempdir().unwrap();
    write(base.path(), "company/pom.xml", "<project/>");
    write(base.path(), "company/.mvn/maven.config", "-Pcompany\n");
    write(base.path(), ".mvn/maven.config", "-Pteam\n");
    let options = |root: &Path| -> Vec<String> {
        collect_build_file_hashes(root, None)
            .into_keys()
            .filter(|key| key.ends_with(".mvn/maven.config"))
            .collect()
    };
    let team = slash_path(&resolved(&base.path().join(".mvn/maven.config")));
    let child =
        "<project><parent><relativePath>../company/pom.xml</relativePath></parent></project>";

    let app = base.path().join("app");
    write(&app, "pom.xml", child);
    assert_eq!(options(&app), [team.as_str()]);
    write(&app, ".mvn/maven.config", "-Papp\n");
    assert_eq!(options(&app), [".mvn/maven.config"]);

    let mixed = base.path().join("mixed");
    write(&mixed, "settings.gradle", "");
    assert!(options(&mixed).is_empty());
    write(&mixed, "tools/pom.xml", "<project/>");
    assert_eq!(options(&mixed), [team.as_str()]);
}

/// REQ-1132: a build file can appear in a module that no walk reaches, and
/// one of another build tool can't.
#[test]
fn a_new_script_in_a_module_no_walk_reaches_is_an_input() {
    let base = tempfile::tempdir().unwrap();
    let base = resolved(base.path());
    let root = base.join("app");
    write(&root, "settings.gradle", "");
    fs::create_dir_all(root.join("src/it/fixture")).unwrap();
    fs::create_dir_all(base.join("shared")).unwrap();
    let config: ProjectConfig = serde_json::from_str(
        r#"{"version":4,"build_system":"gradle","modules":[
            {"id":":shared","path":"../shared","source_roots":[]},
            {"id":":fixture","path":"src/it/fixture","source_roots":[]}]}"#,
    )
    .unwrap();
    let (_, inputs) = build_files_and_inputs(&root, Some(&config));
    for module in [base.join("shared"), root.join("src/it/fixture")] {
        for name in module_files(false) {
            assert!(is_named_input(Path::new(name)), "{name}");
            assert!(inputs.affected_by(&module.join(name)), "{name}");
        }
        let plugin = module.join("buildSrc/src/main/java/Added.java");
        assert!(inputs.affected_by(&plugin), "{}", plugin.display());
        for other in ["MODULE.bazel", "WORKSPACE", "BUILD", "notes.txt"] {
            assert!(!inputs.affected_by(&module.join(other)), "{other}");
        }
    }
    assert!(
        module_files(true)
            .iter()
            .all(|name| is_named_input(Path::new(name)))
    );
}

/// REQ-0678: the options files a `.bazelrc` imports are hashed, whatever
/// their names are, and one that isn't there yet is watched.
#[test]
fn the_option_files_a_bazelrc_imports_are_hashed() {
    let dir = tempfile::tempdir().unwrap();
    let root = resolved(dir.path());
    write(&root, "MODULE.bazel", "");
    write(
        &root,
        ".bazelrc",
        "# import %workspace%/none.rc\nimport %workspace%/tools/ci.rc\n",
    );
    write(
        &root,
        "tools/ci.rc",
        "try-import %workspace%/tools/user.rc\n",
    );
    write(&root, "none.rc", "");
    assert_eq!(hashed(&root, &["tools/ci.rc", "none.rc"]), ["tools/ci.rc"]);
    let (_, inputs) = build_files_and_inputs(&root, None);
    assert!(inputs.affected_by(&root.join("tools/user.rc")));
}

/// REQ-0678: a script applied through a variable of the build is hashed
/// where the walk doesn't reach it, below `src`.
#[test]
fn a_script_applied_through_the_root_directory_is_hashed() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "app/build.gradle",
        "apply from: \"${project.rootDir}/src/build/publish.gradle\"\n",
    );
    write(dir.path(), "src/build/publish.gradle", "// applied\n");
    let script = ["src/build/publish.gradle"];
    assert_eq!(hashed(dir.path(), &script), script);
}

#[test]
fn dot_gradle_and_bare_settings_prefix_are_not_build_inputs() {
    assert!(!is_named_input(Path::new(".gradle")));
    assert!(!is_build_input(Path::new(".gradle")));
    assert!(!is_named_input(Path::new("settings.gradle.")));
    assert!(!names::is_gradle_script(".gradle"));
    assert!(!names::is_gradle_script(".gradle.kts"));
    assert!(names::is_gradle_script("build.gradle"));
}

#[test]
fn referenced_build_inputs_normalizes_parent_references_for_existing_and_missing_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        root,
        "app/build.gradle",
        "apply from: '../scripts/shared.conf'\napply from: '../scripts/missing.conf'\n",
    );
    write(root, "scripts/shared.conf", "a=1\n");

    let mut found = referenced_build_inputs(root, [Path::new("app/build.gradle")]);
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
    let (_, inputs) = build_files_and_inputs(&root, None);
    fs::remove_file(root.join("link")).unwrap();
    assert!(inputs.affected_by(&root.join("link")));
}
