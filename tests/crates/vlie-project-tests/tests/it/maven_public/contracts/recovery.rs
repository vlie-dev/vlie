// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#[cfg(unix)]
use super::super::fixture::calls;
use std::path::Path;
#[cfg(unix)]
use vlie_sync_core::SyncOptions;
use vlie_sync_maven::ant::parse_unpacked_archives;
use vlie_sync_maven::toolchain::JarArtifact;
#[cfg(unix)]
use vlie_sync_maven::{
    pom::parse_reactor, recovery::reactor_classpaths, toolchain::LocalRepository,
};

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
    vlie_test_support::write_executable(
        &mvn,
        r#"#!/bin/sh
echo "$*" >> calls.log
echo "$PWD/repository" > .vlie/local-repository.txt
cd .vlie/fallback-reactor || exit 1
for d in m*; do
    case "$(tr -d '\n' < "$d/pom.xml")" in
      *'<type>test-jar</type>'*) bad=g:log:jar:tests:3-SNAPSHOT ;;
      *'<artifactId>a</artifactId>'*'<version>1</version>'*) bad=g:a:jar:1 ;;
      *'<artifactId>b</artifactId>'*) bad=g:b:jar:1 ;;
      *'<artifactId>unknown</artifactId>'*)
        echo 'unexpected interruption' >&2
        echo 'malformed' > "$d/deps.txt"
        continue ;;
      *'<artifactId>a</artifactId>'*) echo 'g:a:jar:2:compile:/good/a-2.jar' > "$d/deps.txt"
          continue ;;
      *) echo 'g:log:jar:3-SNAPSHOT:compile:/good/log.jar' > "$d/deps.txt"; continue ;;
    esac
    echo "[ERROR] Failed on project $d: Could not resolve dependencies for project \
vlie.synthetic:$d:jar:0"
    echo "[ERROR] Could not find artifact $bad"
done
exit 1
"#,
    )
    .unwrap();
    let options = SyncOptions::new(root.clone());
    let cell = std::cell::OnceCell::new();
    let repo = LocalRepository {
        mvn: &mvn,
        root: &root,
        options: &options,
        path: &cell,
    };
    let recovered = reactor_classpaths(&mvn, &root, &reactor, false, &repo, &options).unwrap();
    let log = calls(&dir);
    assert_eq!(log.lines().count(), 1, "{log}");
    assert!(log.contains("dependency:list") && !log.contains(" -q"));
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

    std::fs::remove_file(&mvn).unwrap();
    let failed = reactor_classpaths(&mvn, &root, &reactor, false, &repo, &options).unwrap();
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
    vlie_test_support::write_executable(
        &mvn,
        "#!/bin/sh\necho \"$PWD/repository\" > .vlie/local-repository.txt\nexit 1\n",
    )
    .unwrap();
    let options = SyncOptions::new(root.clone());
    let cell = std::cell::OnceCell::new();
    let repo = LocalRepository {
        mvn: &mvn,
        root: &root,
        options: &options,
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
    let recovered = reactor_classpaths(&mvn, &root, &reactor, false, &repo, &options).unwrap();
    assert_eq!(
        recovered.compile[0].as_deref().unwrap(),
        ["/m2/only-one.jar"]
    );

    std::fs::remove_file(&mvn).unwrap();
    write_list();
    let recovered = reactor_classpaths(&mvn, &root, &reactor, false, &repo, &options).unwrap();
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
    vlie_test_support::write_executable(
        &mvn,
        r#"#!/bin/sh
echo "$PWD/repository" > .vlie/local-repository.txt
cd .vlie/fallback-reactor || exit 1
for d in m*; do
    case "$(tr -d '\n' < "$d/pom.xml")" in
      *'<artifactId>slf4j-api</artifactId>'*)
        printf '%s\n%s\n' \
          'org.slf4j:slf4j-api:jar:3.0.0-rc0-20260918.134801-1:compile:/m2/slf4j-api-3.0.0-rc0-20260918.134801-1.jar' \
          'org.slf4j:slf4j-trans:jar:1.0:compile:/m2/slf4j-trans-1.0.jar' \
          > "$d/deps.txt"
        ;;
      *'<artifactId>missing-bundle</artifactId>'*)
        echo "[ERROR] Failed on project $d: Could not resolve dependencies for project vlie.synthetic:$d:jar:0"
        echo "[ERROR] Could not find artifact org.osgi:missing-bundle:jar:1.0"
        ;;
    esac
done
exit 1
"#,
    )
    .unwrap();
    let options = SyncOptions::new(root.clone());
    let cell = std::cell::OnceCell::new();
    let repo = LocalRepository {
        mvn: &mvn,
        root: &root,
        options: &options,
        path: &cell,
    };
    let recovered = reactor_classpaths(&mvn, &root, &reactor, false, &repo, &options).unwrap();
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
