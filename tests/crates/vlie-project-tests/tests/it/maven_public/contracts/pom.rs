// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_sync_maven::pom::*;
    use std::path::Path;

    #[test]
    fn a_sibling_on_the_classpath_is_a_module_edge() {
        let reactor = parse_reactor(
            r#"<projects>
              <project><groupId>com.g</groupId><artifactId>lib</artifactId><version>2</version>
                <build><directory>/r/lib/target</directory></build></project>
            </projects>"#,
        );
        let index = ReactorIndex::new(&reactor);
        let jar = Path::new("/m2/repository/com/g/lib/2/lib-2.jar");
        let tests = Path::new("/m2/repository/com/g/lib/2/lib-2-tests.jar");
        let other = Path::new("/m2/repository/com/g/lib/1/lib-1.jar");
        assert_eq!(index.lookup(&reactor, jar, None), Some((0, None)));
        assert_eq!(
            index.lookup(&reactor, tests, None),
            Some((0, Some("test".into())))
        );
        assert_eq!(
            index.lookup(&reactor, Path::new("/r/lib/target/classes"), None),
            Some((0, None))
        );
        assert_eq!(index.lookup(&reactor, other, None), None);

        let repository = Path::new("/data/m2cache");
        let tests = repository.join("com/g/lib/2/lib-2-tests.jar");
        assert_eq!(
            index.lookup(&reactor, &tests, Some(repository)),
            Some((0, Some("test".into())))
        );
        assert_eq!(index.lookup(&reactor, jar, Some(repository)), None);
    }

    #[test]
    fn build_plugins_and_companion_compilers_are_read_from_the_plugins() {
        let doc = roxmltree::Document::parse(
            r#"<build><plugins>
              <plugin><groupId>org.codehaus.gmavenplus</groupId>
                <artifactId>gmavenplus-plugin</artifactId></plugin>
              <plugin><artifactId>scala-maven-plugin</artifactId></plugin>
              <plugin><artifactId>maven-compiler-plugin</artifactId></plugin>
            </plugins></build>"#,
        )
        .unwrap();
        let build = doc.root_element();
        assert_eq!(parse_companion_compilers(build), ["groovyc", "scalac"]);
        assert_eq!(parse_build_plugins(build).len(), 3);
    }
}
