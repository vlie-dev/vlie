// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::path::Path;
    use vlie_sync_maven::ant::*;
    use vlie_sync_maven::toolchain::JarArtifact;

    #[test]
    fn interpolation_reads_properties_and_the_project_version() {
        let doc = roxmltree::Document::parse(
            "<project><version>7</version><properties><a>x</a></properties></project>",
        )
        .unwrap();
        let project = doc.root_element();
        assert_eq!(interpolate("${a}-${project.version}", project), "x-7");
        assert_eq!(interpolate("${missing}.1", project), "${missing}.1");
        assert_eq!(interpolate("1.0", project), "1.0");
        assert_eq!(interpolate("${open", project), "${open");
    }

    #[test]
    fn unpacked_archives_take_the_version_the_build_resolves() {
        let xml = r#"<project>
          <version>3.1</version>
          <properties><lib.version>2.0</lib.version></properties>
          <dependencyManagement><dependencies>
            <dependency><groupId>g</groupId><artifactId>managed</artifactId>
              <version>${lib.version}</version></dependency>
          </dependencies></dependencyManagement>
          <dependencies>
            <dependency><groupId>g</groupId><artifactId>direct</artifactId>
              <version>1.5</version></dependency>
          </dependencies>
          <build><plugins>
            <plugin><artifactId>maven-dependency-plugin</artifactId><executions>
              <execution><phase>generate-sources</phase><goals><goal>unpack</goal></goals>
                <configuration><outputDirectory>/m/target/classes</outputDirectory><artifactItems>
                  <artifactItem><groupId>g</groupId><artifactId>pinned</artifactId>
                    <version>${project.version}</version><classifier>native</classifier>
                    </artifactItem>
                  <artifactItem><groupId>g</groupId><artifactId>managed</artifactId></artifactItem>
                  <artifactItem><groupId>g</groupId><artifactId>direct</artifactId></artifactItem>
                  <artifactItem><groupId>g</groupId><artifactId>unknown</artifactId>
                    <version>${nowhere}</version></artifactItem>
                </artifactItems></configuration></execution>
              <execution><phase>package</phase><goals><goal>unpack</goal></goals>
                <configuration><outputDirectory>/m/target/classes</outputDirectory><artifactItems>
                  <artifactItem><groupId>g</groupId><artifactId>late</artifactId>
                    <version>1</version></artifactItem>
                </artifactItems></configuration></execution>
              <execution><goals><goal>copy</goal></goals>
                <configuration><outputDirectory>/m/target/classes</outputDirectory><artifactItems>
                  <artifactItem><groupId>g</groupId><artifactId>copied</artifactId>
                    <version>1</version></artifactItem>
                </artifactItems></configuration></execution>
              <execution><goals><goal>unpack</goal></goals>
                <configuration><outputDirectory>/m/target/elsewhere</outputDirectory><artifactItems>
                  <artifactItem><groupId>g</groupId><artifactId>aside</artifactId>
                    <version>1</version></artifactItem>
                </artifactItems></configuration></execution>
            </executions></plugin>
          </plugins></build>
        </project>"#;
        let doc = roxmltree::Document::parse(xml).unwrap();
        let project = doc.root_element();
        let build = project
            .children()
            .find(|n| n.has_tag_name("build"))
            .unwrap();
        let found: Vec<JarArtifact> = parse_unpacked_archives(
            project,
            build,
            Path::new("/m/target"),
            Path::new("/m/target/classes"),
        )
        .into_iter()
        .map(|u| u.jar)
        .collect();
        let entry = |a: &str, v: &str, c: Option<&str>| JarArtifact {
            group: "g".to_string(),
            artifact: a.to_string(),
            version: v.to_string(),
            classifier: c.map(str::to_string),
        };
        assert_eq!(
            found,
            [
                entry("pinned", "3.1", Some("native")),
                entry("managed", "2.0", None),
                entry("direct", "1.5", None),
            ]
        );
    }
}

#[test]
fn maven_unit_unpacked_filters_union_compile_and_subtract_test_cleanup() {
    use std::path::Path;
    use vlie_sync_core::config::SourceFilter;
    use vlie_sync_maven::ant::UnpackedArchive;
    use vlie_sync_maven::toolchain::JarArtifact;

    let mut archive = UnpackedArchive {
        jar: JarArtifact {
            group: "g".into(),
            artifact: "a".into(),
            version: "1".into(),
            classifier: None,
        },
        copied_path: None,
        filters: vec![
            SourceFilter {
                includes: vec!["one/**".into()],
                excludes: vec!["**/Hidden.class".into()],
            },
            SourceFilter {
                includes: vec!["two/**".into()],
                excludes: Vec::new(),
            },
        ],
        cleaned_before_test: vec![SourceFilter {
            includes: vec!["one/**".into()],
            excludes: vec!["**/Kept.class".into()],
        }],
    };
    assert!(!archive.is_unfiltered_for_compile());
    for (file, compile, test) in [
        ("one/Hidden.class", false, false),
        ("one/Kept.class", true, true),
        ("one/Cleaned.class", true, false),
        ("two/Other.class", true, true),
        ("three/Other.class", false, false),
    ] {
        assert_eq!(archive.matches_compile(Path::new(file)), compile, "{file}");
        assert_eq!(archive.matches_test(Path::new(file)), test, "{file}");
    }
    archive.filters.push(SourceFilter::default());
    assert!(archive.is_unfiltered_for_compile());
    assert!(archive.matches_compile(Path::new("three/Other.class")));
    assert!(!archive.matches_test(Path::new("one/Cleaned.class")));
}

#[test]
fn maven_unit_copy_recovery_requires_unique_untransformed_internal_source() {
    use std::path::Path;
    use vlie_sync_maven::{
        ant::{recover_copies, source_copies},
        compiler::source_root_config_impl,
    };
    use vlie_test_mocks::MemoryWorkspaceSource;
    let xml = r#"<project><build><plugins><plugin><artifactId>maven-antrun-plugin</artifactId>
      <executions><execution><phase>generate-sources</phase><configuration><target>
        <copy todir="/m/target/good"><fileset dir="/m/shared" excludes="**/Ignored.java"><exclude name="Other.java"/></fileset></copy>
        <copy todir="/m/target/populated"><fileset dir="/m/shared"/></copy>
        <copy todir="/m/target/multiple"><fileset dir="/m/shared"/></copy>
        <copy todir="/m/target/multiple"><fileset dir="/m/other"/></copy>
        <copy todir="/m/target/outside"><fileset dir="/outside"/></copy>
        <copy todir="/m/target/filtered"><fileset dir="/m/shared" includes="*.java"/></copy>
        <copy todir="/m/target/transformed" filtering="true"><fileset dir="/m/shared"/></copy>
        <copy todir="/m/target/plain"><fileset dir="/m/shared"/></copy>
      </target></configuration></execution></executions>
    </plugin></plugins></build></project>"#;
    let doc = roxmltree::Document::parse(xml).unwrap();
    let project = doc.root_element();
    let build = project.first_element_child().unwrap();
    let root = Path::new("/m");
    let copies = source_copies(
        project,
        build,
        Path::new("/m/target"),
        Path::new("/m/target/classes"),
    );
    let mut source = MemoryWorkspaceSource::new(root);
    for directory in ["/m/shared", "/m/other", "/m/target/populated", "/outside"] {
        source.directory(directory);
    }
    let mut roots: Vec<_> = [
        "good",
        "populated",
        "multiple",
        "outside",
        "filtered",
        "transformed",
        "plain",
    ]
    .into_iter()
    .map(|name| source_root_config_impl(&format!("/m/target/{name}"), "source", name != "plain"))
    .collect();
    recover_copies(root, &copies, &mut roots, &source);
    assert_eq!(Path::new(&roots[0].path), Path::new("/m/shared"));
    assert_eq!(roots[0].excludes, ["**/Ignored.java", "Other.java"]);
    for (entry, name) in roots[1..].iter().zip([
        "populated",
        "multiple",
        "outside",
        "filtered",
        "transformed",
        "plain",
    ]) {
        assert_eq!(
            Path::new(&entry.path),
            Path::new(&format!("/m/target/{name}"))
        );
        assert!(entry.excludes.is_empty());
    }
}

#[test]
fn maven_unit_unpack_uses_the_maven_default_test_jar_classifier() {
    use std::path::Path;
    use vlie_sync_maven::ant::parse_unpacked_archives;
    let xml = r#"<project><build><plugins><plugin><artifactId>maven-dependency-plugin</artifactId>
        <executions><execution><phase>generate-resources</phase><goals><goal>unpack</goal></goals>
        <configuration><outputDirectory>/m/target/classes</outputDirectory><artifactItems>
            <artifactItem><groupId>g</groupId><artifactId>lib</artifactId><version>1</version><type>test-jar</type></artifactItem>
            <artifactItem><groupId>g</groupId><artifactId>lib</artifactId><version>1</version><type>test-jar</type><classifier>fixtures</classifier></artifactItem>
        </artifactItems></configuration></execution></executions>
    </plugin></plugins></build></project>"#;
    let doc = roxmltree::Document::parse(xml).unwrap();
    let project = doc.root_element();
    let archives = parse_unpacked_archives(
        project,
        project.first_element_child().unwrap(),
        Path::new("/m/target"),
        Path::new("/m/target/classes"),
    );
    assert_eq!(archives.len(), 2);
    assert_eq!(
        archives[0].jar.path_in(Path::new("/repo")),
        Path::new("/repo/g/lib/1/lib-1-tests.jar")
    );
    assert_eq!(
        archives[1].jar.path_in(Path::new("/repo")),
        Path::new("/repo/g/lib/1/lib-1-fixtures.jar")
    );
}
