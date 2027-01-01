// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maven dependency and generated-root recovery via public sync.

use std::path::Path;

use super::fixture::{archive, calls};
use super::sync_maven;
use vlie_sync_core::SyncOptions;
use vlie_sync_core::config::ClasspathItem;

/// A filtered POM uses the original project's tree, which the model run
/// wrote and one resolve run fetches, without losing the list of a failed
/// module.
#[cfg(unix)]
#[test]
fn the_resolve_run_fetches_a_trees_jars_and_filtered_lists_survive() {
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
    vlie_test_support::write_executable(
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
    vlie_test_support::write_executable(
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

/// A module past an unbuilt reactor sibling gets no tree, and still gets the
/// transitive jars of its external dependencies: the model run holds no
/// resolution goal, and the one resolve run covers every module. A sync takes
/// those two runs.
#[cfg(unix)]
#[test]
fn a_module_past_an_unbuilt_sibling_keeps_its_transitive_jars() {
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
    vlie_test_support::write_executable(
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

#[cfg(unix)]
#[test]
fn antrun_copy_recovers_missing_generated_root_with_exclusions() {
    // protostuff/protostuff@1274351a, protostuff-runtime-md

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
    archive(&root, false);
    let wrapper = root.join("mvnw");
    vlie_test_support::write_executable(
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
