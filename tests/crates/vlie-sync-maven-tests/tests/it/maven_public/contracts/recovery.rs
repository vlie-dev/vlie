// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
#[cfg(unix)]
use vlie_sync_core::SyncOptions;
use vlie_sync_maven::ant::parse_unpacked_archives;
use vlie_sync_maven::toolchain::JarArtifact;
#[cfg(unix)]
use vlie_sync_maven::{
    pom::parse_reactor, recovery::reactor_classpaths, toolchain::LocalRepository,
};
#[cfg(unix)]
use vlie_test_mocks::MockProcessRunner;

#[cfg(unix)]
enum SyntheticResult {
    Listed(&'static str),
    Rejected(&'static str),
    Unproven,
    NoReport,
}

/// Observe the synthetic POMs from the actual process request and write
/// the dependency-list and repository reports Maven would have produced.
#[cfg(unix)]
fn script_synthetic_resolution(
    process: &MockProcessRunner,
    program: &Path,
    respond: impl Fn(&str, &str, &str) -> SyntheticResult + Send + Sync + 'static,
) {
    use std::{fmt::Write as _, io};
    use vlie_core::ProcessOutput;

    process.script_with(program, move |request| {
        let args: Vec<_> = request.args.iter().map(|arg| arg.to_string_lossy()).collect();
        let root = request.current_dir.as_ref().unwrap();
        let output = args.iter().find_map(|arg| arg.strip_prefix("-Doutput=")).unwrap();
        std::fs::write(root.join(output), root.join("repository").display().to_string())?;
        let pom = args.windows(2).find(|pair| pair[0] == "-f").map(|pair| Path::new(&*pair[1])).unwrap();
        let name = args.iter().find_map(|arg| arg.strip_prefix("-DoutputFile=")).unwrap();
        let mut children = std::fs::read_dir(pom.parent().unwrap())?.collect::<io::Result<Vec<_>>>()?;
        children.sort_by_key(|child| child.file_name());
        let mut stdout = String::new();
        let mut stderr = Vec::new();
        for child in children.into_iter().filter(|entry| entry.path().is_dir()) {
            let xml = std::fs::read_to_string(child.path().join("pom.xml"))?;
            let doc = roxmltree::Document::parse(&xml).unwrap();
            let dependency = doc.root_element().children().find(|node| node.has_tag_name("dependencies")).unwrap().children().find(|node| node.has_tag_name("dependency")).unwrap();
            let text = |tag| dependency.children().find(|node| node.has_tag_name(tag)).and_then(|node| node.text());
            match respond(text("artifactId").unwrap(), text("version").unwrap(), text("type").unwrap_or("jar")) {
                SyntheticResult::Listed(report) => std::fs::write(child.path().join(name), report)?,
                SyntheticResult::Rejected(coord) => {
                    let child = child.file_name();
                    let child = child.to_string_lossy();
                    writeln!(stdout, "[ERROR] Failed on project {child}: Could not resolve dependencies for project vlie.synthetic:{child}:jar:0").unwrap();
                    writeln!(stdout, "[ERROR] Could not find artifact {coord}").unwrap();
                }
                SyntheticResult::Unproven => {
                    stderr.extend_from_slice(b"unexpected interruption\n");
                    std::fs::write(child.path().join(name), "malformed")?;
                }
                SyntheticResult::NoReport => {}
            }
        }
        Ok(ProcessOutput { success: false, code: Some(1), stdout: stdout.into_bytes(), stderr })
    });
}

#[test]
fn copied_archives_unzipped_into_classes_by_pre_compile_antrun_are_unpacked_archives() {
    let xml = r#"<project>
      <version>3.50.0</version>
      <properties><spring-boot.version>3.5.8</spring-boot.version></properties>
      <build><plugins>
        <plugin><artifactId>maven-dependency-plugin</artifactId><executions>
          <execution><phase>generate-resources</phase><goals><goal>copy</goal></goals>
            <configuration><artifactItems>
              <artifactItem>
                <groupId>org.springframework.boot</groupId>
                <artifactId>spring-boot-autoconfigure</artifactId>
                <version>${spring-boot.version}</version>
                <outputDirectory>/m/target</outputDirectory>
              </artifactItem>
              <artifactItem>
                <groupId>org.example</groupId>
                <artifactId>renamed-lib</artifactId>
                <version>1.2.3</version>
                <outputDirectory>/m/target/staged</outputDirectory>
                <destFileName>custom.jar</destFileName>
              </artifactItem>
              <artifactItem>
                <groupId>org.example</groupId>
                <artifactId>never-unzipped</artifactId>
                <version>1.0</version>
                <outputDirectory>/m/target</outputDirectory>
              </artifactItem>
              <artifactItem>
                <groupId>org.example</groupId>
                <artifactId>post-compile-unzipped</artifactId>
                <version>1.0</version>
                <outputDirectory>/m/target</outputDirectory>
              </artifactItem>
            </artifactItems></configuration></execution>
        </executions></plugin>
        <plugin><artifactId>maven-antrun-plugin</artifactId><executions>
          <execution><phase>process-resources</phase><goals><goal>run</goal></goals>
            <configuration><target>
              <unzip src="/m/target/spring-boot-autoconfigure-3.5.8.jar" dest="/m/target/classes"/>
              <unjar dest="${project.build.outputDirectory}">
                <fileset dir="/m/target/staged" includes="custom.jar"/>
              </unjar>
            </target></configuration></execution>
          <execution><phase>process-classes</phase><goals><goal>run</goal></goals>
            <configuration><target>
              <unzip src="/m/target/post-compile-unzipped-1.0.jar" dest="/m/target/classes"/>
            </target></configuration></execution>
        </executions></plugin>
      </plugins></build>
    </project>"#;
    let doc = roxmltree::Document::parse(xml).unwrap();
    let project = doc.root_element();
    let build = project
        .children()
        .find(|n| n.has_tag_name("build"))
        .unwrap();
    let found = parse_unpacked_archives(
        project,
        build,
        Path::new("/m/target"),
        Path::new("/m/target/classes"),
    );
    assert_eq!(
        found.into_iter().map(|item| item.jar).collect::<Vec<_>>(),
        [
            JarArtifact {
                group: "org.springframework.boot".to_string(),
                artifact: "spring-boot-autoconfigure".to_string(),
                version: "3.5.8".to_string(),
                classifier: None,
            },
            JarArtifact {
                group: "org.example".to_string(),
                artifact: "renamed-lib".to_string(),
                version: "1.2.3".to_string(),
                classifier: None,
            },
        ]
    );
}

/// Reduced from logback's reactor with unresolved test jars and commonmark-java's
/// independent module dependencies. A version missing from one child's graph
/// cannot invalidate a different version or classifier in another one.
#[cfg(unix)]
#[test]
fn one_recovery_invocation_isolates_versions_classifiers_and_unknown_failures() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    use std::fmt::Write as _;
    let mut xml = String::from("<projects>");
    for (name, deps) in [
        (
            "left",
            [("a", "1", "jar"), ("log", "3-SNAPSHOT", "test-jar")],
        ),
        ("right", [("b", "1", "jar"), ("a", "2", "jar")]),
        (
            "other",
            [
                ("unknown", "1-SNAPSHOT", "jar"),
                ("log", "3-SNAPSHOT", "jar"),
            ],
        ),
    ] {
        write!(
            xml,
            "<project><groupId>r</groupId><artifactId>{name}</artifactId><version>1</version>\
             <build><directory>{}/{name}/target</directory></build><dependencies>",
            root.display()
        )
        .unwrap();
        for (artifact, version, kind) in deps {
            write!(
                xml,
                "<dependency><groupId>g</groupId><artifactId>{artifact}</artifactId>\
                 <version>{version}</version><type>{kind}</type></dependency>"
            )
            .unwrap();
        }
        xml.push_str("</dependencies></project>");
    }
    xml.push_str("</projects>");
    let reactor = parse_reactor(&xml);
    let mvn = root.join("mvnw");
    let options = SyncOptions::new(root.clone());
    let cell = std::cell::OnceCell::new();
    let process = MockProcessRunner::new();
    script_synthetic_resolution(&process, &mvn, |artifact, version, kind| {
        match (artifact, version, kind) {
            (_, _, "test-jar") => SyntheticResult::Rejected("g:log:jar:tests:3-SNAPSHOT"),
            ("a", "1", _) => SyntheticResult::Rejected("g:a:jar:1"),
            ("b", _, _) => SyntheticResult::Rejected("g:b:jar:1"),
            ("unknown", _, _) => SyntheticResult::Unproven,
            ("a", "2", _) => SyntheticResult::Listed("g:a:jar:2:compile:/good/a-2.jar"),
            ("log", _, _) => SyntheticResult::Listed("g:log:jar:3-SNAPSHOT:compile:/good/log.jar"),
            _ => panic!("unexpected synthetic dependency {artifact}:{version}:{kind}"),
        }
    });
    let runner = vlie_sync_maven::runner::MavenRunner::new(&mvn, &root, &options, &process, None);
    let repo = LocalRepository {
        runner,
        path: &cell,
    };
    let recovered = reactor_classpaths(&reactor, false, &repo).unwrap();
    let requests = process.recorded_requests();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].args.iter().any(|arg| arg == "dependency:list"));
    assert!(!requests[0].args.iter().any(|arg| arg == "-q"));
    assert_eq!(
        recovered.unresolved[0],
        ["g:a:1", "g:log:test-jar:tests:3-SNAPSHOT"]
    );
    assert_eq!(recovered.unresolved[1], ["g:b:1"]);
    assert_eq!(recovered.compile[1].as_deref().unwrap(), ["/good/a-2.jar"]);
    assert_eq!(recovered.unresolved[2], ["g:unknown:1-SNAPSHOT"]);
    let other = recovered.compile[2].as_ref().unwrap();
    assert!(other[0].ends_with("g/unknown/1-SNAPSHOT/unknown-1-SNAPSHOT.jar"));
    assert_eq!(other[1], "/good/log.jar");

    process.script_err(&mvn, std::io::ErrorKind::NotFound, "missing Maven");
    let failed = reactor_classpaths(&reactor, false, &repo).unwrap();
    assert_eq!(failed.unresolved[1], ["g:b:1", "g:a:2"]);
    assert_eq!(failed.compile[1].as_ref().unwrap().len(), 2);
    assert!(failed.compile[2].as_ref().unwrap()[0].ends_with("unknown-1-SNAPSHOT.jar"));
}

/// A list Maven wrote for a filtered module survives a resolve run that
/// proves nothing: it fails to start, or resolves no coordinate.
#[cfg(unix)]
#[test]
fn a_filtered_list_survives_a_resolve_run_that_proves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let xml = format!(
        "<projects><project><groupId>r</groupId><artifactId>app</artifactId>\
         <version>1</version><build><directory>{}/app/target</directory><plugins>\
         <plugin><artifactId>maven-dependency-plugin</artifactId><configuration>\
         <includeArtifactIds>only-one</includeArtifactIds></configuration></plugin>\
         </plugins></build><dependencies><dependency><groupId>g</groupId>\
         <artifactId>a</artifactId><version>1</version></dependency></dependencies>\
         </project></projects>",
        root.display()
    );
    let reactor = parse_reactor(&xml);
    assert!(reactor[0].classpath_report_filtered);
    std::fs::create_dir_all(root.join("app/.vlie")).unwrap();
    let mvn = root.join("mvnw");
    let options = SyncOptions::new(root.clone());
    let cell = std::cell::OnceCell::new();
    let process = MockProcessRunner::new();
    script_synthetic_resolution(&process, &mvn, |_, _, _| SyntheticResult::NoReport);
    let runner = vlie_sync_maven::runner::MavenRunner::new(&mvn, &root, &options, &process, None);
    let repo = LocalRepository {
        runner,
        path: &cell,
    };
    let write_list = || {
        std::fs::write(
            root.join("app/.vlie/dependencies.txt"),
            "The following files have been resolved:\n   g:only-one:jar:1:compile:/m2/only-one.jar\n",
        )
        .unwrap();
    };
    write_list();
    let recovered = reactor_classpaths(&reactor, false, &repo).unwrap();
    assert_eq!(
        recovered.compile[0].as_deref().unwrap(),
        ["/m2/only-one.jar"]
    );

    process.script_err(&mvn, std::io::ErrorKind::NotFound, "missing Maven");
    write_list();
    let recovered = reactor_classpaths(&reactor, false, &repo).unwrap();
    assert_eq!(
        recovered.compile[0].as_deref().unwrap(),
        ["/m2/only-one.jar"]
    );
}

/// Remote `-SNAPSHOT` artifacts resolve in `dependency:list` under their
/// timestamped version (for example `3.0.0-rc0-20260918.134801-1`), and
/// `bundle` dependencies report `:jar:` when Maven Resolver fails to find
/// them; synthetic child matching must recognize both.
#[cfg(unix)]
#[test]
fn synthetic_recovery_matches_timestamped_snapshots_and_bundle_failures() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let xml = format!(
        "<projects><project>\
         <groupId>ch.qos.logback</groupId><artifactId>classic</artifactId><version>1</version>\
         <build><directory>{}/classic/target</directory></build>\
         <dependencies>\
           <dependency><groupId>org.slf4j</groupId><artifactId>slf4j-api</artifactId>\
             <version>3.0.0-rc0-SNAPSHOT</version></dependency>\
           <dependency><groupId>org.osgi</groupId><artifactId>missing-bundle</artifactId>\
             <version>1.0</version><type>bundle</type></dependency>\
         </dependencies>\
         </project></projects>",
        root.display()
    );
    let reactor = parse_reactor(&xml);
    let mvn = root.join("mvnw");
    let options = SyncOptions::new(root.clone());
    let cell = std::cell::OnceCell::new();
    let process = MockProcessRunner::new();
    script_synthetic_resolution(&process, &mvn, |artifact, _, _| match artifact {
        "slf4j-api" => SyntheticResult::Listed(concat!(
            "org.slf4j:slf4j-api:jar:3.0.0-rc0-20260918.134801-1:compile:/m2/slf4j-api-3.0.0-rc0-20260918.134801-1.jar\n",
            "org.slf4j:slf4j-trans:jar:1.0:compile:/m2/slf4j-trans-1.0.jar\n"
        )),
        "missing-bundle" => SyntheticResult::Rejected("org.osgi:missing-bundle:jar:1.0"),
        _ => panic!("unexpected synthetic dependency {artifact}"),
    });
    let runner = vlie_sync_maven::runner::MavenRunner::new(&mvn, &root, &options, &process, None);
    let repo = LocalRepository {
        runner,
        path: &cell,
    };
    let recovered = reactor_classpaths(&reactor, false, &repo).unwrap();
    assert_eq!(
        recovered.compile[0].as_deref().unwrap(),
        [
            "/m2/slf4j-api-3.0.0-rc0-20260918.134801-1.jar",
            "/m2/slf4j-trans-1.0.jar"
        ],
        "timestamped remote snapshot must match and keep its transitive dependencies"
    );
    assert_eq!(
        recovered.unresolved[0],
        ["org.osgi:missing-bundle:bundle:1.0"],
        "bundle failure reported as :jar: by Maven Resolver must be confirmed unresolved \
         without leaving a fabricated path on the classpath"
    );
}

#[test]
fn maven_unit_generator_plugin_matching_requires_full_coordinates() {
    use vlie_sync_maven::{
        pom::parse_reactor,
        recovery::{reactor_plugin_coordinates, uses_reactor_plugin},
    };
    let projects = parse_reactor(
        r#"<projects>
      <project><groupId>g</groupId><artifactId>builder</artifactId><version>1</version><packaging>maven-plugin</packaging>
        <build><directory>/r/builder/target</directory></build></project>
      <project><groupId>g</groupId><artifactId>consumer</artifactId><version>1</version>
        <build><directory>/r/consumer/target</directory><plugins><plugin><groupId>g</groupId>
          <artifactId>builder</artifactId></plugin></plugins></build></project>
      <project><groupId>g</groupId><artifactId>unrelated</artifactId><version>1</version>
        <build><directory>/r/unrelated/target</directory><plugins><plugin><groupId>other</groupId>
          <artifactId>builder</artifactId></plugin></plugins></build></project>
      <project><artifactId>missing-group</artifactId><packaging>maven-plugin</packaging>
        <build><directory>/r/invalid/target</directory></build></project>
    </projects>"#,
    );
    let plugin_coordinates = reactor_plugin_coordinates(&projects);
    assert_eq!(plugin_coordinates.len(), 1);
    assert!(plugin_coordinates.contains(&("g", "builder")));
    assert!(!uses_reactor_plugin(&projects[0], &plugin_coordinates));
    assert!(uses_reactor_plugin(&projects[1], &plugin_coordinates));
    assert!(!uses_reactor_plugin(&projects[2], &plugin_coordinates));
}
