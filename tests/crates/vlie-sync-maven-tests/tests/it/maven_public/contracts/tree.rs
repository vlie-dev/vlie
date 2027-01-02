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

#[test]
fn maven_unit_repository_policy_merges_same_urls_and_escapes_text() {
    use vlie_sync_maven::{
        pom::parse_reactor,
        tree::{collect_reactor_repositories, write_repositories_xml},
    };
    let xml = r#"<projects>
      <project><build><directory>/r/a/target</directory></build><repositories>
        <repository><url>https://repo.example/path?a=1&amp;b=2</url>
           <releases><enabled>false</enabled></releases></repository>
        <repository><url> </url></repository>
      </repositories></project>
      <project><build><directory>/r/b/target</directory></build><repositories>
        <repository><id>repo&amp;mirror</id><url>https://repo.example/path?a=1&amp;b=2</url>
           <releases><enabled>true</enabled></releases><snapshots><enabled>false</enabled></snapshots></repository>
        <repository><url>https://another.example/</url></repository>
      </repositories></project>
    </projects>"#;
    let reactor = parse_reactor(xml);
    let repos = collect_reactor_repositories(&reactor);
    assert_eq!(repos.len(), 2);
    assert_eq!(repos[0].id, "repo&mirror");
    assert_eq!(repos[0].releases_enabled, Some(true));
    assert_eq!(repos[0].snapshots_enabled, Some(false));
    let mut rendered = String::new();
    write_repositories_xml(&mut rendered, &repos);
    let doc = roxmltree::Document::parse(&rendered).unwrap();
    let texts = |tag| {
        doc.descendants()
            .filter(move |node| node.has_tag_name(tag))
            .filter_map(|node| node.text())
            .collect::<Vec<_>>()
    };
    assert_eq!(texts("id"), ["repo&mirror", "repo-1"]);
    assert_eq!(
        texts("url"),
        [
            "https://repo.example/path?a=1&b=2",
            "https://another.example/"
        ]
    );
    assert_eq!(texts("enabled"), ["true", "false"]);
}

#[test]
fn maven_unit_diagnostics_do_not_poison_other_recovery_children() {
    use vlie_sync_maven::tree::extract_unresolvable_full_coordinates;
    let output = "\
[ERROR] Could not find artifact g:orphan:jar:1\n\
[ERROR] Failed on project m2: Could not resolve dependencies for project vlie.synthetic:m2:jar:0\n\
[ERROR] Could not find artifact g:classes:test-jar:1\n\
[INFO] Finished child\n\
[ERROR] Could not find artifact g:after:jar:1\n\
[ERROR] Failed on project outside: Could not resolve dependencies for project g:outside:jar:0\n\
[ERROR] Could not find artifact g:other:jar:1\n";
    let errors = extract_unresolvable_full_coordinates(output);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[&2].len(), 1);
    let coordinate = errors[&2].iter().next().unwrap();
    assert_eq!(coordinate.artifact, "classes");
    assert_eq!(coordinate.classifier.as_deref(), Some("tests"));
}

#[test]
fn unreadable_report_content_does_not_claim_an_empty_classpath() {
    use vlie_sync_maven::tree::module_report;
    let report = module_report("aborted before writing dependencies");
    assert!(report.tree.is_none());
    assert!(report.list.is_none());
    for valid in [
        "",
        "none\n",
        "The following files have been resolved:\n   none\n",
    ] {
        assert_eq!(module_report(valid).list.unwrap().len(), 0);
    }
    let report =
        module_report("The following files have been resolved:\n  g:a:jar:1:compile:/m2/a.jar\n");
    assert_eq!(report.list.unwrap().len(), 1);
}
