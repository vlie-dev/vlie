// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_sync_maven::tree::*;

    use vlie_sync_maven::pom::parse_reactor;

    #[test]
    fn a_dependency_list_gives_each_entry_its_scope_and_file() {
        let text = "\nThe following files have been resolved:\n\
             \x20  org.a:a:jar:1.0:compile:/m2/org/a/a/1.0/a-1.0.jar -- module org.a\n\
             \x20  org.b:b:jar:tests:2.0:test:/r/b/target/test-classes\n\
             \x20  org.c:c:jar:3.0:provided:/m2/c-3.0.jar (optional)\n\
             \x20  none\n";
        assert_eq!(
            dependency_list(text),
            [
                ("compile", "/m2/org/a/a/1.0/a-1.0.jar"),
                ("test", "/r/b/target/test-classes"),
                ("provided", "/m2/c-3.0.jar"),
            ]
            .map(|(s, f)| (s.to_string(), f.to_string()))
            .to_vec()
        );
    }

    #[test]
    fn a_dependency_list_leaves_out_a_pom_type_descriptor() {
        let text = "\nThe following files have been resolved:\n\
             \x20  com.kohlschutter.junixsocket:junixsocket-core:pom:2.11.1:test:\
             /m2/junixsocket-core/2.11.1/junixsocket-core-2.11.1.pom\n\
             \x20  com.kohlschutter.junixsocket:junixsocket-common:jar:2.11.1:test:\
             /m2/junixsocket-common/2.11.1/junixsocket-common-2.11.1.jar\n";
        assert_eq!(
            dependency_list(text),
            [(
                "test".to_string(),
                "/m2/junixsocket-common/2.11.1/junixsocket-common-2.11.1.jar".to_string()
            )]
        );
    }

    #[test]
    fn a_model_run_report_holds_the_tree_then_the_list() {
        let both = "x:app:jar:1\n+- g:a:jar:1:compile\n\\- g:b:pom:1:compile\n\
                    \nThe following files have been resolved:\n   g:a:jar:1:compile:/m2/a-1.jar\n";
        let report = module_report(both);
        let tree = report.tree.unwrap();
        assert_eq!(tree.len(), 1);
        assert_eq!(tree[0].artifact, "a");
        assert_eq!(
            report.list.unwrap(),
            [("compile".to_string(), "/m2/a-1.jar".to_string())]
        );

        // `dependency:list` failed after the tree was written.
        let tree_only = module_report("x:app:jar:1\n\\- g:a:jar:1:compile\n");
        assert_eq!(tree_only.tree.unwrap().len(), 1);
        assert!(tree_only.list.is_none());

        // No tree at all: the whole report is a list.
        let list_only = module_report(
            "\nThe following files have been resolved:\n   g:a:jar:1:compile:/m2/a-1.jar\n",
        );
        assert!(list_only.tree.is_none());
        assert_eq!(list_only.list.unwrap().len(), 1);
    }

    #[test]
    fn tree_dependencies_pin_exact_versions_without_transitives() {
        let artifacts = tree_artifacts("x:app:jar:1\n\\- g:a:test-jar:tests:2:test\n");
        let deps = tree_dependencies(&artifacts);
        assert_eq!(deps.len(), 1);
        assert_eq!(
            (
                deps[0].version.as_str(),
                deps[0].classifier.as_deref(),
                deps[0].scope.as_str()
            ),
            ("2", Some("tests"), "test")
        );
        assert_eq!(deps[0].exclusions, [("*".to_string(), "*".to_string())]);
    }

    #[test]
    fn declared_repository_release_and_snapshot_flags_are_preserved_in_synthetic_xml() {
        let xml = r#"<projects>
          <project>
            <groupId>x</groupId><artifactId>a</artifactId><version>1</version>
            <build><directory>/r/a/target</directory></build>
            <repositories>
              <repository>
                <id>sonatype-snapshots</id>
                <url>https://oss.sonatype.org/content/repositories/snapshots</url>
                <releases><enabled>false</enabled></releases>
                <snapshots><enabled>true</enabled></snapshots>
              </repository>
            </repositories>
          </project>
        </projects>"#;
        let reactor = parse_reactor(xml);
        let repos = collect_reactor_repositories(&reactor);
        let mut out = String::new();
        write_repositories_xml(&mut out, &repos);
        assert!(out.contains(
            "<releases><enabled>false</enabled></releases><snapshots><enabled>true</enabled>\
              </snapshots>"
        ));
    }
}
