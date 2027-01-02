// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::path::Path;
    use vlie_sync_maven::reactor::*;
    use vlie_test_mocks::MemoryWorkspaceSource;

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
        let root = Path::new("/m");
        let source = MemoryWorkspaceSource::new(root);
        let paths: Vec<String> = reactor_poms(root, &source)
            .into_iter()
            .map(|m| m.path)
            .collect();
        assert_eq!(paths, ["."]);
    }

    #[test]
    fn reactor_poms_follows_nested_aggregators_and_pom_file_entries() {
        let root = Path::new("/m");
        let mut source = MemoryWorkspaceSource::new(root);
        let mut write = |path: &str, text: &str| source.file(root.join(path), text);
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
        let mut modules: Vec<(String, bool)> = reactor_poms(root, &source)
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

#[test]
fn maven_unit_module_listing_reads_only_nonblank_direct_entries() {
    let document = roxmltree::Document::parse(
        r#"<project>
      <modules><module> a </module><module> </module><module/>
        <other><module>nested</module></other><module>b</module></modules>
      <profiles><profile><modules><module>a</module><module> c </module></modules>
        <configuration><modules><module>ignored</module></modules></configuration>
      </profile></profiles>
    </project>"#,
    )
    .unwrap();
    assert_eq!(
        vlie_sync_maven::reactor::listed_modules(document.root_element()),
        ["a", "b", "c"]
    );
}

#[test]
fn maven_unit_reactor_ignores_non_project_xml_and_unreadable_descriptors() {
    use std::path::Path;
    use vlie_sync_maven::reactor::reactor_poms;
    use vlie_test_mocks::MemoryWorkspaceSource;
    let root = Path::new("/m");
    let mut source = MemoryWorkspaceSource::new(root);
    source.file(
        root.join("pom.xml"),
        "<settings><modules><module>fake</module></modules></settings>",
    );
    source.file(root.join("fake/pom.xml"), "<project/>");
    assert_eq!(reactor_poms(root, &source).len(), 1);
    source.file(
        root.join("pom.xml"),
        "<project><modules><module>child</module><module>outside</module></modules></project>",
    );
    source.unreadable(root.join("child/pom.xml"));
    source.file("/external/pom.xml", "<project/>");
    source.link(root.join("outside"), "/external");
    let mut paths: Vec<_> = reactor_poms(root, &source)
        .into_iter()
        .map(|module| (module.path, module.aggregator))
        .collect();
    paths.sort();
    assert_eq!(paths, [(".".into(), false), ("child".into(), false)]);
}
