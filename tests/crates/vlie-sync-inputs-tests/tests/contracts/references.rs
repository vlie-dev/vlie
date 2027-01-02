// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use vlie_sync_inputs::hashes::{build_files_and_inputs_from, referenced_build_inputs_from};
use vlie_test_mocks::MemoryWorkspaceSource;

/// REQ-0678: an applied script decides the model, however it is applied.
#[test]
fn applied_scripts_are_found_in_every_form_a_script_writes_them() {
    let root = std::path::absolute("virtual-applied-scripts").unwrap();
    let mut source = MemoryWorkspaceSource::new(&root);
    source.file(root.join("settings.gradle"), "");
    let descriptor = Path::new("app/build.gradle");
    for (script, expected) in [
        ("apply from: 'a.txt'", Some("app/a.txt")),
        ("apply(from: \"a.txt\")", Some("app/a.txt")),
        ("apply(from = \"$rootDir/a.txt\")", Some("a.txt")),
        ("apply from: \"${project.rootDir}/a.txt\"", Some("a.txt")),
        (
            "apply from: \"${rootProject.rootDir}/a.txt\"",
            Some("a.txt"),
        ),
        (
            "apply from: \"$project.projectDir/a.txt\"",
            Some("app/a.txt"),
        ),
        ("apply { from(\"a.txt\") }", Some("app/a.txt")),
        ("apply { from(rootProject.file(\"a.txt\")) }", Some("a.txt")),
        ("apply from: rootProject.file('a.txt')", Some("a.txt")),
        ("apply from: \"$shared/a.txt\"", None),
        ("apply from: 'https://example.com/a.gradle'", None),
        ("apply plugin: 'java'", None),
    ] {
        source.file(root.join(descriptor), script);
        let mut paths = vec![descriptor.to_path_buf()];
        paths.extend(expected.map(PathBuf::from));
        paths.sort();
        assert_eq!(
            referenced_build_inputs_from(&source, &root, [descriptor]),
            paths,
            "{script}"
        );
    }
}

/// REQ-0678: the POMs a POM names are found through its document type,
/// and an empty `relativePath` turns the lookup of the parent off.
#[test]
fn a_pom_names_its_parent_and_the_modules_of_every_profile() {
    let root = std::path::absolute("virtual-pom-references").unwrap();
    let mut source = MemoryWorkspaceSource::new(&root);
    let descriptor = Path::new("app/pom.xml");
    let xml = "<!DOCTYPE project [<!ENTITY v \"1\">]>\n\
         <project xmlns=\"http://maven.apache.org/POM/4.0.0\"><version>&v;</version>\n\
         <parent><artifactId>p</artifactId></parent>\n\
         <modules><module>core\\pom-17.xml</module><module>${extra}</module></modules>\n\
         <profiles><profile><modules><module>docs</module></modules></profile></profiles>\n\
         </project>";
    source.file(root.join(descriptor), xml);
    source.directory(root.join("app/docs"));
    assert_eq!(
        referenced_build_inputs_from(&source, &root, [descriptor]),
        [
            "app/core/pom-17.xml",
            "app/docs/pom.xml",
            "app/pom.xml",
            "pom.xml"
        ]
        .map(PathBuf::from)
    );
    for unnamed in ["", " ", "${parent.dir}/pom.xml"] {
        let pom =
            format!("<project><parent><relativePath>{unnamed}</relativePath></parent></project>");
        source.file(root.join(descriptor), pom);
        assert_eq!(
            referenced_build_inputs_from(&source, &root, [descriptor]),
            [descriptor.to_path_buf()],
            "{unnamed}"
        );
    }
    let split = "<project><parent><relativePath><!-- a -->../a<!-- b -->/b.xml\n\
                 </relativePath></parent></project>";
    source.file(root.join(descriptor), split);
    assert_eq!(
        referenced_build_inputs_from(&source, &root, [descriptor]),
        ["a/b.xml", "app/pom.xml"].map(PathBuf::from)
    );
}

/// REQ-0678: a plugin project applies Gradle's plugin for it by its short
/// or its full id.
#[test]
fn a_plugin_project_is_recognized_by_every_id_of_its_plugin() {
    let root = std::path::absolute("virtual-plugin-inputs").unwrap();
    let mut source = MemoryWorkspaceSource::new(&root);
    source.file(root.join("settings.gradle"), "includeBuild('logic')");
    source.file(root.join("logic/settings.gradle"), "");
    source.file(root.join("logic/src/main/kotlin/Plugin.kt"), "class Plugin");
    for (script, plugin) in [
        ("plugins { `kotlin-dsl` }", true),
        ("plugins { `kotlin-dsl-base` }", true),
        (
            "plugins { id(\"org.gradle.kotlin.kotlin-dsl\") version \"6.4.2\" }",
            true,
        ),
        ("plugins { id 'java-gradle-plugin' }", true),
        ("plugins { id 'org.gradle.java-gradle-plugin' }", true),
        ("apply plugin: \"org.gradle.groovy-gradle-plugin\"", true),
        ("plugins { `java-library` }", false),
        ("plugins { id 'com.acme.java-gradle-plugin' }", false),
        ("// builds no java-gradle-plugin", false),
    ] {
        source.file(root.join("logic/build.gradle"), script);
        let (states, inputs) = build_files_and_inputs_from(&source, &root, None);
        assert_eq!(
            states.contains_key("logic/src/main/kotlin/Plugin.kt"),
            plugin,
            "{script}"
        );
        assert_eq!(
            inputs
                .plugin_trees()
                .any(|tree| tree == root.join("logic/src/main")),
            plugin,
            "{script}"
        );
    }
}

#[test]
fn only_project_documents_declare_reactor_build_inputs() {
    let root = std::path::absolute("virtual-reactor-documents").unwrap();
    let mut source = MemoryWorkspaceSource::new(&root);
    let descriptor = Path::new("pom.xml");
    for invalid in [
        "<settings><parent/><modules><module>wrong</module></modules></settings>",
        "<project><module>unfinished",
        "<!DOCTYPE project SYSTEM 'file:///unavailable'><project>&external;</project>",
    ] {
        source.file(root.join(descriptor), invalid);
        assert_eq!(
            referenced_build_inputs_from(&source, &root, [descriptor]),
            [descriptor.to_path_buf()],
            "{invalid}"
        );
    }
    source.file(
        root.join(descriptor),
        "<project><subprojects><subproject>child/pom.xml</subproject></subprojects></project>",
    );
    assert_eq!(
        referenced_build_inputs_from(&source, &root, [descriptor]),
        ["child/pom.xml", "pom.xml"].map(PathBuf::from)
    );
}
