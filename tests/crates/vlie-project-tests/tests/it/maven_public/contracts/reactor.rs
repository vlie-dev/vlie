// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_sync_maven::reactor::*;


    fn listed(xml: &str) -> Vec<String> {
        listed_modules(roxmltree::Document::parse(xml).unwrap().root_element())
    }

    /// pmd's root POM declares a `<profile>` of two modules before its own
    /// list of forty-one; both are indexed, the project's own first.
    #[test]
    fn listed_modules_reads_the_project_list_ahead_of_profiles_and_deduplicates() {
        assert_eq!(
            listed(
                "<project><profiles><profile><id>fast</id><modules>\
                 <module>cli</module><module>core</module></modules></profile></profiles>\
                 <modules><module>core</module><module>java</module></modules></project>"
            ),
            ["core", "java", "cli"]
        );
    }

    #[test]
    fn listed_modules_is_empty_for_a_single_module_pom() {
        assert!(listed("<project></project>").is_empty());
    }

    #[test]
    fn reactor_poms_is_the_root_alone_when_its_pom_is_missing() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let paths: Vec<String> = reactor_poms(&root).into_iter().map(|m| m.path).collect();
        assert_eq!(paths, ["."]);
    }

    #[test]
    fn reactor_poms_follows_nested_aggregators_and_pom_file_entries() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap().join("root");
        let write = |path: &str, text: &str| {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(
            "pom.xml",
            "<project><packaging>pom</packaging><modules>\
             <module>group</module><module>../outside</module></modules></project>",
        );
        write(
            "group/pom.xml",
            "<project><packaging>pom</packaging><modules>\
             <module>leaf/other-pom.xml</module><module>..</module></modules></project>",
        );
        write("group/leaf/other-pom.xml", "<project/>");
        write("../outside/pom.xml", "<project/>");
        let mut modules: Vec<(String, bool)> = reactor_poms(&root)
            .into_iter()
            .map(|m| (m.path, m.aggregator))
            .collect();
        modules.sort();
        assert_eq!(
            modules,
            [
                (".".to_string(), true),
                ("group".to_string(), true),
                ("group/leaf".to_string(), false),
            ]
        );
    }
}
