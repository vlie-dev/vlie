// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maven dependency and generated-root recovery via public sync.

use std::path::Path;

use super::fixture::{archive, sync_model_with_process};
use vlie_core::{ProcessOutput, ProcessRequest};
use vlie_sync_core::SyncOptions;
use vlie_sync_core::config::ClasspathItem;
use vlie_test_mocks::MockProcessRunner;

fn output(code: i32, stdout: &str) -> ProcessOutput {
    ProcessOutput {
        success: code == 0,
        code: Some(code),
        stdout: stdout.as_bytes().to_vec(),
        stderr: Vec::new(),
    }
}

fn write_effective(request: &ProcessRequest, xml: &str) -> std::io::Result<()> {
    let path = request
        .args
        .iter()
        .find_map(|arg| arg.to_str()?.strip_prefix("-Doutput="))
        .unwrap();
    std::fs::write(path, xml)
}

fn write_report(module: &Path, text: &str) -> std::io::Result<()> {
    let dir = module.join(".vlie");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("dependencies.txt"), text)
}

fn synthetic_children(
    request: &ProcessRequest,
) -> std::io::Result<Option<Vec<std::path::PathBuf>>> {
    let Some(pom) = request
        .args
        .windows(2)
        .find(|pair| pair[0] == "-f")
        .map(|pair| Path::new(&pair[1]))
    else {
        return Ok(None);
    };
    let folder = pom.parent().unwrap();
    let children = std::fs::read_dir(folder)?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    Ok(Some(children))
}

fn request_log(requests: &[ProcessRequest]) -> String {
    requests
        .iter()
        .map(|request| {
            request
                .args
                .iter()
                .map(|arg| arg.to_string_lossy())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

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
    let effective = format!(
        r#"<projects>
  <project>
<groupId>x</groupId><artifactId>a</artifactId><version>1</version>
<repositories><repository><id>custom</id><url>https://repo.example.test/maven</url>
  </repository></repositories>
<build>
  <directory>{canon}/a/target</directory>
  <sourceDirectory>{canon}/a/src/main/java</sourceDirectory>
  <plugins>
    <plugin><artifactId>maven-compiler-plugin</artifactId><executions><execution>
      <id>default-compile</id><goals><goal>compile</goal></goals></execution></executions>
      </plugin>
    <plugin><artifactId>maven-dependency-plugin</artifactId><configuration>
      <includeArtifactIds>only-one</includeArtifactIds></configuration></plugin>
  </plugins>
</build>
  </project>
  <project>
<groupId>x</groupId><artifactId>b</artifactId><version>1</version>
<build>
  <directory>{canon}/b/target</directory>
  <sourceDirectory>{canon}/b/src/main/java</sourceDirectory>
  <testSourceDirectory>{canon}/b/src/test/java</testSourceDirectory>
  <plugins>
    <plugin><artifactId>maven-compiler-plugin</artifactId><executions><execution>
      <id>default-compile</id><goals><goal>compile</goal></goals></execution><execution>
      <id>default-testCompile</id><goals><goal>testCompile</goal></goals></execution>
      </executions></plugin>
  </plugins>
</build>
  </project>
</projects>"#,
        canon = canon.display()
    );
    let process = MockProcessRunner::new();
    let program = canon.join("mvnw");
    vlie_test_support::write_executable(&program, "").unwrap();
    let present = canon.join("repository/org/existing/present/1.0/present-1.0.jar");
    let resolved = resolved_missing.clone();
    process.script_with(program, move |request| {
        let cwd = request.current_dir.as_ref().unwrap();
        if request.args.iter().any(|arg| arg == "help:effective-pom") {
            write_effective(request, &effective)?;
            write_report(&cwd.join("a"), &format!("The following files have been resolved:\n   org.existing:present:jar:1.0:compile:{}\n", present.display()))?;
            write_report(&cwd.join("b"), "x:b:jar:1\n+- x:a:executable-war:1:test\n+- org.existing:present:jar:1.0:compile\n\\- org.eclipse.sisu:org.eclipse.sisu.plexus:eclipse-plugin:0.9.0:compile\n")?;
            return Ok(output(1, ""));
        }
        if let Some(children) = synthetic_children(request)? {
            for child in children {
                let xml = std::fs::read_to_string(child.join("pom.xml"))?;
                if xml.contains("<artifactId>present</artifactId>") {
                    std::fs::write(child.join("deps.txt"), format!("org.existing:present:jar:1.0:compile:{}\n", present.display()))?;
                } else {
                    assert!(xml.contains("<artifactId>org.eclipse.sisu.plexus</artifactId>"));
                    std::fs::create_dir_all(resolved.parent().unwrap())?;
                    std::fs::write(&resolved, "jar")?;
                    std::fs::write(child.join("deps.txt"), format!("org.eclipse.sisu:org.eclipse.sisu.plexus:jar:0.9.0:compile:{}\n", resolved.display()))?;
                }
            }
        }
        Ok(output(0, ""))
    });
    let options = SyncOptions::new(root.to_path_buf());
    let (project, requests) = sync_model_with_process(&dir, &options, &process);

    let log = request_log(&requests);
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
    let effective = format!(
        r#"<projects>
  <project>
<groupId>io.protostuff</groupId><artifactId>protostuff-maven-plugin</artifactId>
  <version>1.9.0-SNAPSHOT</version>
<packaging>maven-plugin</packaging>
<build>
  <directory>{canon}/plugin/target</directory>
  <sourceDirectory>{canon}/plugin/src/main/java</sourceDirectory>
  <plugins><plugin><artifactId>maven-compiler-plugin</artifactId><executions><execution>
    <id>default-compile</id><goals><goal>compile</goal></goals></execution></executions>
    </plugin></plugins>
</build>
  </project>
  <project>
<groupId>io.protostuff</groupId><artifactId>protostuff-runtime-md</artifactId>
  <version>1.9.0-SNAPSHOT</version>
<build>
  <directory>{canon}/runtime-md/target</directory>
  <sourceDirectory>{canon}/runtime-md/src/main/java</sourceDirectory>
  <plugins><plugin><artifactId>maven-compiler-plugin</artifactId><executions><execution>
    <id>default-compile</id><goals><goal>compile</goal></goals></execution></executions>
    </plugin></plugins>
</build>
  </project>
  <project>
<groupId>io.protostuff</groupId><artifactId>protostuff-it</artifactId>
  <version>1.9.0-SNAPSHOT</version>
<build>
  <directory>{canon}/it/target</directory>
  <sourceDirectory>{canon}/it/src/main/java</sourceDirectory>
  <plugins>
    <plugin><artifactId>maven-compiler-plugin</artifactId><executions><execution>
      <id>default-compile</id><goals><goal>compile</goal></goals></execution></executions>
      </plugin>
    <plugin><groupId>io.protostuff</groupId><artifactId>protostuff-maven-plugin</artifactId>
      <version>1.9.0-SNAPSHOT</version></plugin>
  </plugins>
</build>
  </project>
</projects>"#,
        canon = canon.display()
    );
    let process = MockProcessRunner::new();
    let program = canon.join("mvnw");
    vlie_test_support::write_executable(&program, "").unwrap();
    process.script_with(program, move |request| {
        if request.args.iter().any(|arg| arg == "help:effective-pom") {
            write_effective(request, &effective)?;
            return Ok(output(1, ""));
        }
        Ok(output(0, ""))
    });

    let options = SyncOptions::new(root.to_path_buf());
    let (_, requests) = sync_model_with_process(&dir, &options, &process);

    let log = request_log(&requests);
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
    let process = MockProcessRunner::new();
    let program = root.join("mvnw");
    vlie_test_support::write_executable(&program, "").unwrap();
    process.script_with(program, move |request| {
        let cwd = request.current_dir.as_ref().unwrap();
        if request.args.iter().any(|arg| arg == "help:effective-pom") {
            write_effective(request, &std::fs::read_to_string(cwd.join("effective-pom.fixture"))?)?;
            write_report(&cwd.join("core"), "r:core:jar:1-SNAPSHOT\n\\- g:util:jar:1:compile\n")?;
            return Ok(output(1, ""));
        }
        if let Some(children) = synthetic_children(request)? {
            write_effective(request, &cwd.join("repository").display().to_string())?;
            for child in children {
                let xml = std::fs::read_to_string(child.join("pom.xml"))?;
                let report = if xml.contains("<artifactId>guice</artifactId>") {
                    "com.google.inject:guice:jar:7.0.0:compile:/m2/guice-7.0.0.jar\njakarta.inject:jakarta.inject-api:jar:2.0.1:compile:/m2/jakarta.inject-api-2.0.1.jar"
                } else {
                    assert!(xml.contains("<artifactId>util</artifactId>"));
                    "g:util:jar:1:compile:/m2/util-1.jar"
                };
                std::fs::write(child.join("deps.txt"), report)?;
            }
        }
        Ok(output(0, ""))
    });
    let (project, requests) =
        sync_model_with_process(&dir, &SyncOptions::new(root.clone()), &process);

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
    let log = request_log(&requests);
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
    let effective = format!(
        r#"<projects><project><groupId>g</groupId><artifactId>md</artifactId>
<version>1</version><build>
  <directory>{root}/md/target</directory>
  <sourceDirectory>{root}/md/src/main/java</sourceDirectory>
  <plugins>
    <plugin><artifactId>maven-compiler-plugin</artifactId><executions>
      <execution><goals><goal>compile</goal></goals></execution>
    </executions></plugin>
    <plugin><artifactId>maven-antrun-plugin</artifactId><executions>
      <execution><phase>generate-sources</phase><goals><goal>run</goal></goals>
        <configuration><target>
          <copy todir='{root}/md/target/extra'>
            <fileset dir='../shared/src/main/java'>
              <exclude name='**/RuntimeEnv.java'/>
            </fileset>
          </copy>
        </target></configuration>
      </execution>
    </executions></plugin>
    <plugin><artifactId>build-helper-maven-plugin</artifactId><executions>
      <execution><goals><goal>add-source</goal></goals>
        <configuration><sources><source>{root}/md/target/extra</source></sources></configuration>
      </execution>
    </executions></plugin>
  </plugins>
</build><dependencies><dependency><groupId>g</groupId><artifactId>lib</artifactId>
<version>1</version></dependency></dependencies></project>
<project><groupId>g</groupId><artifactId>blocker</artifactId><version>1</version>
<build><directory>{root}/blocker/target</directory></build></project></projects>"#,
        root = root.display()
    );
    let process = MockProcessRunner::new();
    let wrapper = root.join("mvnw");
    vlie_test_support::write_executable(&wrapper, "").unwrap();
    process.script_with(wrapper, move |request| {
        let cwd = request.current_dir.as_ref().unwrap();
        if request.args.iter().any(|arg| arg == "help:effective-pom") {
            write_effective(request, &effective)?;
            write_report(&cwd.join("blocker"), "none")?;
            return Ok(output(1, "[ERROR] Reactor blocked before the copy"));
        }
        if let Some(children) = synthetic_children(request)? {
            for child in children {
                let xml = std::fs::read_to_string(child.join("pom.xml"))?;
                assert!(xml.contains("<artifactId>lib</artifactId>"));
                std::fs::write(
                    child.join("deps.txt"),
                    format!("g:lib:jar:1:compile:{}/lib.jar", cwd.display()),
                )?;
            }
        }
        Ok(output(0, ""))
    });
    let sync = || {
        sync_model_with_process(&dir, &SyncOptions::new(root.clone()), &process)
            .0
            .modules
            .into_iter()
            .find(|module| module.id == ":md")
            .unwrap()
    };
    let module = sync();
    assert!(process.recorded_requests().iter().any(|request| {
        request
            .args
            .iter()
            .any(|arg| arg.to_string_lossy().contains("fallback-reactor"))
    }));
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
