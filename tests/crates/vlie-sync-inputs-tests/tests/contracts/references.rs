// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::path::{Path, PathBuf};
    use vlie_sync_inputs::hashes::references::*;

    /// REQ-0678: an applied script decides the model, however it is applied.
    #[test]
    fn applied_scripts_are_found_in_every_form_a_script_writes_them() {
        let (script_dir, build_root) = (Path::new("/w/app"), Path::new("/w"));
        for (script, expected) in [
            ("apply from: 'a.txt'", Some("/w/app/a.txt")),
            ("apply(from: \"a.txt\")", Some("/w/app/a.txt")),
            ("apply(from = \"$rootDir/a.txt\")", Some("/w/a.txt")),
            ("apply from: \"${project.rootDir}/a.txt\"", Some("/w/a.txt")),
            (
                "apply from: \"${rootProject.rootDir}/a.txt\"",
                Some("/w/a.txt"),
            ),
            (
                "apply from: \"$project.projectDir/a.txt\"",
                Some("/w/app/a.txt"),
            ),
            ("apply { from(\"a.txt\") }", Some("/w/app/a.txt")),
            (
                "apply { from(rootProject.file(\"a.txt\")) }",
                Some("/w/a.txt"),
            ),
            ("apply from: rootProject.file('a.txt')", Some("/w/a.txt")),
            ("apply from: \"$shared/a.txt\"", None),
            ("apply from: 'https://example.com/a.gradle'", None),
        ] {
            let found = applied_scripts(script);
            assert_eq!(found.len(), 1, "{script}");
            let (path, from_root) = &found[0];
            assert_eq!(
                resolve_gradle_path(path, script_dir, build_root, *from_root),
                expected.map(PathBuf::from),
                "{script}"
            );
        }
        assert!(applied_scripts("apply plugin: 'java'").is_empty());
    }

    /// REQ-0678: the POMs a POM names are found through its document type,
    /// and an empty `relativePath` turns the lookup of the parent off.
    #[test]
    fn a_pom_names_its_parent_and_the_modules_of_every_profile() {
        let named = NamedPoms::of(
            "<!DOCTYPE project [<!ENTITY v \"1\">]>\
             <project xmlns=\"http://maven.apache.org/POM/4.0.0\"><version>&v;</version>\
             <parent><artifactId>p</artifactId></parent>\
             <modules><module>core\\pom-17.xml</module><module>${extra}</module></modules>\
             <profiles><profile><modules><module>docs</module></modules></profile></profiles>\
             </project>",
        );
        assert_eq!(
            named,
            NamedPoms {
                parent: Some("../pom.xml".into()),
                modules: vec!["core/pom-17.xml".into(), "docs".into()],
            }
        );
        for unnamed in ["", " ", "${parent.dir}/pom.xml"] {
            let pom = format!(
                "<project><parent><relativePath>{unnamed}</relativePath></parent></project>"
            );
            assert_eq!(NamedPoms::of(&pom), NamedPoms::default(), "{unnamed}");
        }
        let split = "<project><parent><relativePath><!-- a -->../a<!-- b -->/b.xml\
                     </relativePath></parent></project>";
        assert_eq!(NamedPoms::of(split).parent.as_deref(), Some("../a/b.xml"));
    }

    /// REQ-0678: a plugin project applies Gradle's plugin for it by its short
    /// or its full id.
    #[test]
    fn a_plugin_project_is_recognized_by_every_id_of_its_plugin() {
        for script in [
            "plugins { `kotlin-dsl` }",
            "plugins { `kotlin-dsl-base` }",
            "plugins { id(\"org.gradle.kotlin.kotlin-dsl\") version \"6.4.2\" }",
            "plugins { id 'java-gradle-plugin' }",
            "plugins { id 'org.gradle.java-gradle-plugin' }",
            "apply plugin: \"org.gradle.groovy-gradle-plugin\"",
        ] {
            assert!(builds_plugins(script), "{script}");
        }
        for script in [
            "plugins { `java-library` }",
            "plugins { id 'com.acme.java-gradle-plugin' }",
            "// builds no java-gradle-plugin",
        ] {
            assert!(!builds_plugins(script), "{script}");
        }
    }
}
