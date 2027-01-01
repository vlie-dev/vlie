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
