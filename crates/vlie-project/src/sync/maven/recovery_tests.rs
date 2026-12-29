// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::ant::parse_unpacked_archives;
#[cfg(unix)]
use super::lifecycle_tests::calls;
use super::toolchain::JarArtifact;
use super::*;

/// A filtered POM uses the original project's tree, which the model run
/// wrote and one resolve run fetches, without losing the list of a failed
/// module.
#[cfg(unix)]
#[test]
fn the_resolve_run_fetches_a_trees_jars_and_filtered_lists_survive() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("pom.xml"),
        "<project><modules><module>a</module><module>b</module></modules></project>",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("a/src/main/java")).unwrap();
    std::fs::create_dir_all(root.join("b/src/main/java")).unwrap();
    std::fs::create_dir_all(root.join("b/src/test/java")).unwrap();
    let repo = root.join("repository");
    std::fs::create_dir_all(repo.join("org/existing/present/1.0")).unwrap();
    std::fs::write(
        repo.join("org/existing/present/1.0/present-1.0.jar"),
        b"jar",
    )
    .unwrap();
    let canon = root.canonicalize().unwrap();
    let resolved_missing = canon
        .join("repository/org/eclipse/sisu/org.eclipse.sisu.plexus")
        .join("0.9.0/org.eclipse.sisu.plexus-0.9.0.jar");
    std::fs::write(
        root.join("mvnw"),
        format!(
            "#!/bin/sh\nhere=\"$(dirname \"$0\")\"\necho \"$@\" >> \"$here/calls.log\"\n\
             case \"$*\" in\n\
             *fallback-reactor*)\n\
               cd .vlie/fallback-reactor || exit 1\n\
               for d in m*; do\n\
                 case \"$(tr -d '\\n' < \"$d/pom.xml\")\" in\n\
                   *'<artifactId>present</artifactId>'*)\n\
                     echo 'org.existing:present:jar:1.0:compile:{present}' > \"$d/deps.txt\";;\n\
                   *'<artifactId>org.eclipse.sisu.plexus</artifactId>'*)\n\
                     mkdir -p \"$(dirname '{resolved}')\"; printf jar > '{resolved}'\n\
                     echo 'org.eclipse.sisu:org.eclipse.sisu.plexus:jar:0.9.0:compile:{resolved}' \
                       > \"$d/deps.txt\";;\n\
                 esac\n\
               done\n\
               exit 0;;\n\
             *help:effective-pom*)\n\
               mkdir -p .vlie a/.vlie b/.vlie\n\
               printf 'x:b:jar:1\\n+- x:a:executable-war:1:test\\n\
                   +- org.existing:present:jar:1.0:compile\\n\\\\- \
                   org.eclipse.sisu:org.eclipse.sisu.plexus:eclipse-plugin:0.9.0:compile\\n' \
                   > b/.vlie/dependencies.txt\n\
               printf 'The following files have been resolved:\
                   \\n   org.existing:present:jar:1.0:compile:{present}\\n' \
                   > a/.vlie/dependencies.txt\n\
               cat > .vlie/effective-pom.xml <<'EOF'\n\
<projects>\n\
  <project>\n\
<groupId>x</groupId><artifactId>a</artifactId><version>1</version>\n\
<repositories><repository><id>custom</id><url>https://repo.example.test/maven</url>\
  </repository></repositories>\n\
<build>\n\
  <directory>{canon}/a/target</directory>\n\
  <sourceDirectory>{canon}/a/src/main/java</sourceDirectory>\n\
  <plugins>\n\
    <plugin><artifactId>maven-compiler-plugin</artifactId><executions><execution>\
      <id>default-compile</id><goals><goal>compile</goal></goals></execution></executions>\
      </plugin>\n\
    <plugin><artifactId>maven-dependency-plugin</artifactId><configuration>\
      <includeArtifactIds>only-one</includeArtifactIds></configuration></plugin>\n\
  </plugins>\n\
</build>\n\
  </project>\n\
  <project>\n\
<groupId>x</groupId><artifactId>b</artifactId><version>1</version>\n\
<build>\n\
  <directory>{canon}/b/target</directory>\n\
  <sourceDirectory>{canon}/b/src/main/java</sourceDirectory>\n\
  <testSourceDirectory>{canon}/b/src/test/java</testSourceDirectory>\n\
  <plugins>\n\
    <plugin><artifactId>maven-compiler-plugin</artifactId><executions><execution>\
      <id>default-compile</id><goals><goal>compile</goal></goals></execution><execution>\
      <id>default-testCompile</id><goals><goal>testCompile</goal></goals></execution>\
      </executions></plugin>\n\
  </plugins>\n\
</build>\n\
  </project>\n\
</projects>\n\
EOF\n\
               exit 1;;\n\
             esac\nexit 0\n",
            resolved = resolved_missing.display(),
            present = canon
                .join("repository/org/existing/present/1.0/present-1.0.jar")
                .display(),
            canon = canon.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(root.join("mvnw"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let options = SyncOptions::new(root.to_path_buf());
    let project = sync_maven(root, &options).unwrap();

    let log = calls(&dir);
    assert!(!log.contains("dependency:go-offline"), "log:\n{log}");
    assert!(log.contains("-Denforcer.skip=true"), "log:\n{log}");
    assert!(log.contains("-Drat.skip=true"), "log:\n{log}");

    // Filtered module `a` wrote no tree in this fake script, so its
    // existing `dependencies.txt` must not be clobbered with None.
    let mod_a = project.modules.iter().find(|m| m.id == ":a").unwrap();
    let a_main = mod_a
        .compilations
        .iter()
        .find(|c| c.name == "main")
        .unwrap();
    assert_eq!(a_main.classpath.len(), 1, "module a clobbered: {a_main:?}");

    // Missed module `b` gets both external jars and drops executable-war.
    let mod_b = project.modules.iter().find(|m| m.id == ":b").unwrap();
    let b_main = mod_b
        .compilations
        .iter()
        .find(|c| c.name == "main")
        .unwrap();
    let b_paths: Vec<&str> = b_main
        .classpath
        .iter()
        .filter_map(|item| match item {
            ClasspathItem::Archive { index } => Some(project.jar_pool[*index].path.as_str()),
            ClasspathItem::Compilation { .. } => None,
        })
        .collect();
    assert_eq!(
        b_paths.len(),
        2,
        "expected present + eclipse-plugin, got {b_paths:?}"
    );
    assert!(
        b_paths
            .iter()
            .any(|p| p.ends_with("org.eclipse.sisu.plexus-0.9.0.jar")),
        "got {b_paths:?}"
    );
    let b_test = mod_b
        .compilations
        .iter()
        .find(|c| c.name == "test")
        .unwrap();
    assert!(
        b_test.classpath.iter().all(|item| !matches!(
            item,
            ClasspathItem::Archive { index }
                if project.jar_pool[*index].path.contains("executable-war")
        )),
        "executable-war must be excluded: {b_test:?}"
    );
    // The resolve run fetched the archive the tree names.
    assert!(resolved_missing.is_file(), "{log}");
    assert_eq!(log.lines().count(), 2, "{log}");
    assert!(log.lines().next().unwrap().contains("dependency:tree"));
    assert!(!log.contains("build-classpath"), "{log}");
    assert!(!log.contains("resolve-external.xml"));
}

#[cfg(unix)]
#[test]
fn generate_missed_sources_skips_modules_using_unbuilt_reactor_plugins() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("pom.xml"),
        "<project><modules><module>plugin</module><module>runtime-md</module>\
          <module>it</module></modules></project>",
    )
    .unwrap();
    for m in ["plugin", "runtime-md", "it"] {
        std::fs::create_dir_all(root.join(m).join("src/main/java")).unwrap();
    }
    let canon = root.canonicalize().unwrap();
    let calls_log = canon.join("calls.log");
    std::fs::write(
        root.join("mvnw"),
        format!(
            "#!/bin/sh\n\
printf '%s\\n' \"$*\" >> \"{calls_log}\"\n\
case \"$*\" in\n\
  *help:effective-pom*)\n\
mkdir -p \"{canon}/.vlie\"\n\
cat > \"{canon}/.vlie/effective-pom.xml\" <<'EOF'\n\
<projects>\n\
  <project>\n\
<groupId>io.protostuff</groupId><artifactId>protostuff-maven-plugin</artifactId>\
  <version>1.9.0-SNAPSHOT</version>\n\
<packaging>maven-plugin</packaging>\n\
<build>\n\
  <directory>{canon}/plugin/target</directory>\n\
  <sourceDirectory>{canon}/plugin/src/main/java</sourceDirectory>\n\
  <plugins><plugin><artifactId>maven-compiler-plugin</artifactId><executions><execution>\
    <id>default-compile</id><goals><goal>compile</goal></goals></execution></executions>\
    </plugin></plugins>\n\
</build>\n\
  </project>\n\
  <project>\n\
<groupId>io.protostuff</groupId><artifactId>protostuff-runtime-md</artifactId>\
  <version>1.9.0-SNAPSHOT</version>\n\
<build>\n\
  <directory>{canon}/runtime-md/target</directory>\n\
  <sourceDirectory>{canon}/runtime-md/src/main/java</sourceDirectory>\n\
  <plugins><plugin><artifactId>maven-compiler-plugin</artifactId><executions><execution>\
    <id>default-compile</id><goals><goal>compile</goal></goals></execution></executions>\
    </plugin></plugins>\n\
</build>\n\
  </project>\n\
  <project>\n\
<groupId>io.protostuff</groupId><artifactId>protostuff-it</artifactId>\
  <version>1.9.0-SNAPSHOT</version>\n\
<build>\n\
  <directory>{canon}/it/target</directory>\n\
  <sourceDirectory>{canon}/it/src/main/java</sourceDirectory>\n\
  <plugins>\n\
    <plugin><artifactId>maven-compiler-plugin</artifactId><executions><execution>\
      <id>default-compile</id><goals><goal>compile</goal></goals></execution></executions>\
      </plugin>\n\
    <plugin><groupId>io.protostuff</groupId><artifactId>protostuff-maven-plugin</artifactId>\
      <version>1.9.0-SNAPSHOT</version></plugin>\n\
  </plugins>\n\
</build>\n\
  </project>\n\
</projects>\n\
EOF\n\
exit 1\n\
;;\n\
esac\n\
exit 0\n",
            calls_log = calls_log.display(),
            canon = canon.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(root.join("mvnw"), std::fs::Permissions::from_mode(0o755)).unwrap();

    let options = SyncOptions::new(root.to_path_buf());
    sync_maven(root, &options).unwrap();

    let log = std::fs::read_to_string(&calls_log).unwrap();
    let missed_gen = log
        .lines()
        .skip(1)
        .find(|l| l.starts_with("process-test-sources"))
        .unwrap_or_else(|| panic!("expected missed source generation run, got:\n{log}"));
    assert!(
        missed_gen.contains("-Dmaven.main.skip=true"),
        "missed source generation must skip main compile: {missed_gen}"
    );
    assert!(
        missed_gen.contains("runtime-md"),
        "runtime-md must be included in missed source generation: {missed_gen}"
    );
    let pl_arg = missed_gen
        .split_whitespace()
        .skip_while(|&a| a != "-pl")
        .nth(1)
        .unwrap_or("");
    assert!(
        !pl_arg.split(',').any(|m| m == "it"),
        "module referencing unbuilt reactor sibling plugin must be \
            excluded from generate_missed_sources: {missed_gen}"
    );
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
    use std::os::unix::fs::PermissionsExt;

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
    std::fs::write(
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
    std::fs::set_permissions(&mvn, std::fs::Permissions::from_mode(0o755)).unwrap();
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

/// A module past an unbuilt reactor sibling gets no tree, and still gets the
/// transitive jars of its external dependencies: the model run holds no
/// resolution goal, and the one resolve run covers every module. A sync takes
/// those two runs.
#[cfg(unix)]
#[test]
fn a_module_past_an_unbuilt_sibling_keeps_its_transitive_jars() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(
        root.join("pom.xml"),
        "<project><modules><module>core</module><module>app</module></modules></project>",
    )
    .unwrap();
    let module = |name: &str, dependencies: &str| {
        std::fs::create_dir_all(root.join(name).join("src/main/java")).unwrap();
        format!(
            "<project><groupId>r</groupId><artifactId>{name}</artifactId>\
             <version>1-SNAPSHOT</version><build><directory>{root}/{name}/target</directory>\
             <sourceDirectory>{root}/{name}/src/main/java</sourceDirectory><plugins>\
             <plugin><artifactId>maven-compiler-plugin</artifactId><executions><execution>\
             <id>default-compile</id><goals><goal>compile</goal></goals></execution>\
             </executions></plugin></plugins></build><dependencies>{dependencies}</dependencies></project>",
            root = root.display()
        )
    };
    let util = "<dependency><groupId>g</groupId><artifactId>util</artifactId>\
                <version>1</version></dependency>";
    let sibling_and_guice = "<dependency><groupId>r</groupId><artifactId>core</artifactId>\
         <version>1-SNAPSHOT</version></dependency>\
         <dependency><groupId>com.google.inject</groupId><artifactId>guice</artifactId>\
         <version>7.0.0</version></dependency>";
    std::fs::write(
        root.join("effective-pom.fixture"),
        format!(
            "<projects>{}{}</projects>",
            module("core", util),
            module("app", sibling_and_guice)
        ),
    )
    .unwrap();
    std::fs::write(
        root.join("mvnw"),
        r#"#!/bin/sh
echo "$*" >> calls.log
case "$*" in
  *help:effective-pom*)
    mkdir -p .vlie core/.vlie
    cp effective-pom.fixture .vlie/effective-pom.xml
    # `app` sits past the unbuilt sibling: only `core` gets a tree, and
    # neither gets a list.
    printf 'r:core:jar:1-SNAPSHOT\n\\- g:util:jar:1:compile\n' > core/.vlie/dependencies.txt
    exit 1;;
  *fallback-reactor*)
    echo "$PWD/repository" > .vlie/local-repository.txt
    cd .vlie/fallback-reactor || exit 1
    for d in m*; do
      case "$(tr -d '\n' < "$d/pom.xml")" in
        *'<artifactId>guice</artifactId>'*)
          printf '%s\n%s\n' \
            'com.google.inject:guice:jar:7.0.0:compile:/m2/guice-7.0.0.jar' \
            'jakarta.inject:jakarta.inject-api:jar:2.0.1:compile:/m2/jakarta.inject-api-2.0.1.jar' \
            > "$d/deps.txt" ;;
        *) echo 'g:util:jar:1:compile:/m2/util-1.jar' > "$d/deps.txt" ;;
      esac
    done
    exit 0;;
esac
exit 0
"#,
    )
    .unwrap();
    std::fs::set_permissions(root.join("mvnw"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let project = sync_maven(&root, &SyncOptions::new(root.clone())).unwrap();

    let main_archives = |id: &str| -> Vec<String> {
        let module = project.modules.iter().find(|m| m.id == id).unwrap();
        let main = module
            .compilations
            .iter()
            .find(|c| c.name == "main")
            .unwrap();
        main.classpath
            .iter()
            .filter_map(|item| match item {
                ClasspathItem::Archive { index } => Some(project.jar_pool[*index].path.clone()),
                ClasspathItem::Compilation { .. } => None,
            })
            .collect()
    };
    let log = calls(&dir);
    let app = main_archives(":app");
    assert!(
        app.contains(&"/m2/jakarta.inject-api-2.0.1.jar".to_string()),
        "{app:?}\n{log}"
    );
    assert!(app.contains(&"/m2/guice-7.0.0.jar".to_string()), "{app:?}");
    assert_eq!(main_archives(":core"), ["/m2/util-1.jar"], "{log}");
    assert_eq!(log.lines().count(), 2, "{log}");
    let model = log.lines().next().unwrap();
    assert!(model.contains("dependency:tree"), "{log}");
    assert!(!model.contains("build-classpath"), "{log}");
    assert!(
        log.lines().nth(1).unwrap().contains("help:evaluate"),
        "{log}"
    );
}

/// A list Maven wrote for a filtered module survives a resolve run that
/// proves nothing: it fails to start, or resolves no coordinate.
#[cfg(unix)]
#[test]
fn a_filtered_list_survives_a_resolve_run_that_proves_nothing() {
    use std::os::unix::fs::PermissionsExt;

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
    std::fs::write(
        &mvn,
        "#!/bin/sh\necho \"$PWD/repository\" > .vlie/local-repository.txt\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&mvn, std::fs::Permissions::from_mode(0o755)).unwrap();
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

#[cfg(unix)]
#[test]
fn antrun_copy_recovers_missing_generated_root_with_exclusions() {
    // protostuff/protostuff@1274351a, protostuff-runtime-md
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let shared = root.join("shared/src/main/java");
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::write(shared.join("Runtime.java"), "class Runtime {}").unwrap();
    std::fs::create_dir_all(root.join("md/src/main/java")).unwrap();
    std::fs::write(
        root.join("pom.xml"),
        "<project><modules><module>md</module><module>blocker</module></modules></project>",
    )
    .unwrap();
    super::lifecycle_tests::archive(&root, false);
    let wrapper = root.join("mvnw");
    std::fs::write(
        &wrapper,
        r#"#!/bin/sh
case "$*" in
*fallback-reactor*)
  touch fallback-ran
  for d in .vlie/fallback-reactor/m*; do
    echo "g:lib:jar:1:compile:$PWD/lib.jar" > "$d/deps.txt"
  done
  exit 0;;
*help:effective-pom*)
mkdir -p blocker/.vlie
echo none > blocker/.vlie/dependencies.txt
printf '%s' "<projects><project><groupId>g</groupId><artifactId>md</artifactId>
<version>1</version><build>
  <directory>$PWD/md/target</directory>
  <sourceDirectory>$PWD/md/src/main/java</sourceDirectory>
  <plugins>
    <plugin><artifactId>maven-compiler-plugin</artifactId><executions>
      <execution><goals><goal>compile</goal></goals></execution>
    </executions></plugin>
    <plugin><artifactId>maven-antrun-plugin</artifactId><executions>
      <execution><phase>generate-sources</phase><goals><goal>run</goal></goals>
        <configuration><target>
          <copy todir='$PWD/md/target/extra'>
            <fileset dir='../shared/src/main/java'>
              <exclude name='**/RuntimeEnv.java'/>
            </fileset>
          </copy>
        </target></configuration>
      </execution>
    </executions></plugin>
    <plugin><artifactId>build-helper-maven-plugin</artifactId><executions>
      <execution><goals><goal>add-source</goal></goals>
        <configuration><sources><source>$PWD/md/target/extra</source></sources></configuration>
      </execution>
    </executions></plugin>
  </plugins>
</build><dependencies><dependency><groupId>g</groupId><artifactId>lib</artifactId>
<version>1</version></dependency></dependencies></project>
<project><groupId>g</groupId><artifactId>blocker</artifactId><version>1</version>
<build><directory>$PWD/blocker/target</directory></build></project></projects>" \
  > .vlie/effective-pom.xml
echo '[ERROR] Reactor blocked before the copy'
exit 1;;
esac
"#,
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let sync = || {
        sync_maven(&root, &SyncOptions::new(root.clone()))
            .unwrap()
            .modules
            .into_iter()
            .find(|module| module.id == ":md")
            .unwrap()
    };
    let module = sync();
    assert!(root.join("fallback-ran").is_file());
    assert!(!module.compilations[0].generated_sources_incomplete);
    assert!(module.unresolved_dependencies.is_empty());
    let extra = &module.source_roots[1];
    assert_eq!(Path::new(&extra.path), shared);
    assert!(extra.excludes_path(Path::new("pkg/RuntimeEnv.java")));
    assert!(!extra.excludes_path(Path::new("Runtime.java")));
    assert!(module.compilations[0].source_roots.contains(&extra.path));

    let actual = root.join("md/target/extra");
    std::fs::create_dir_all(&actual).unwrap();
    assert_eq!(Path::new(&sync().source_roots[1].path), actual);
}

/// Remote `-SNAPSHOT` artifacts resolve in `dependency:list` under their
/// timestamped version (for example `3.0.0-rc0-20260918.134801-1`), and
/// `bundle` dependencies report `:jar:` when Maven Resolver fails to find
/// them; synthetic child matching must recognize both.
#[cfg(unix)]
#[test]
fn synthetic_recovery_matches_timestamped_snapshots_and_bundle_failures() {
    use std::os::unix::fs::PermissionsExt;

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
    std::fs::write(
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
    std::fs::set_permissions(&mvn, std::fs::Permissions::from_mode(0o755)).unwrap();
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
