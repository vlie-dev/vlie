// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#[cfg(unix)]
use super::fixture::archive;
use super::sync_maven;
use std::path::{Path, PathBuf};
use vlie_sync_core::{ProjectConfig, SyncOptions};

#[cfg(unix)]
#[test]
fn effective_pom_fallback_resolves_siblings_and_external_deps_when_list_fails() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("pom.xml"),
        "<project><modules><module>core</module><module>app</module></modules></project>",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("core/src/main/java")).unwrap();
    std::fs::create_dir_all(root.join("core/src/test/java")).unwrap();
    std::fs::create_dir_all(root.join("app/src/main/java")).unwrap();
    std::fs::create_dir_all(root.join("app/src/test/java")).unwrap();
    let canon = root.canonicalize().unwrap();
    let good_jar = archive(&canon, false);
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
<groupId>x</groupId><artifactId>core</artifactId><version>1.0</version>\n\
<build>\n\
  <directory>{canon}/core/target</directory>\n\
  <sourceDirectory>{canon}/core/src/main/java</sourceDirectory>\n\
  <testSourceDirectory>{canon}/core/src/test/java</testSourceDirectory>\n\
  <plugins>\n\
    <plugin><artifactId>maven-compiler-plugin</artifactId><executions>\n\
      <execution><id>default-compile</id><goals><goal>compile</goal></goals></execution>\n\
      <execution><id>default-testCompile</id><goals><goal>testCompile</goal></goals></execution>\n\
    </executions></plugin>\n\
  </plugins>\n\
</build>\n\
<dependencies>\n\
  <dependency><groupId>org.example</groupId><artifactId>good</artifactId>\
    <version>1.0</version><scope>compile</scope></dependency>\n\
</dependencies>\n\
  </project>\n\
  <project>\n\
<groupId>x</groupId><artifactId>app</artifactId><version>1.0</version>\n\
<build>\n\
  <directory>{canon}/app/target</directory>\n\
  <sourceDirectory>{canon}/app/src/main/java</sourceDirectory>\n\
  <testSourceDirectory>{canon}/app/src/test/java</testSourceDirectory>\n\
  <plugins>\n\
    <plugin><artifactId>maven-compiler-plugin</artifactId><executions>\n\
      <execution><id>default-compile</id><goals><goal>compile</goal></goals></execution>\n\
      <execution><id>default-testCompile</id><goals><goal>testCompile</goal></goals></execution>\n\
    </executions></plugin>\n\
  </plugins>\n\
</build>\n\
<dependencies>\n\
  <dependency><groupId>x</groupId><artifactId>core</artifactId><version>1.0</version>\
    <scope>compile</scope></dependency>\n\
  <dependency><groupId>x</groupId><artifactId>core</artifactId><version>1.0</version>\
    <type>test-jar</type><scope>test</scope></dependency>\n\
  <dependency><groupId>org.example</groupId><artifactId>missing</artifactId>\
    <version>1.0-SNAPSHOT</version><scope>compile</scope></dependency>\n\
</dependencies>\n\
  </project>\n\
</projects>\n\
EOF\n\
exit 1\n\
;;\n\
  *fallback-reactor*)\n\
pom=\"\"\n\
prev=\"\"\n\
for a in \"$@\"; do\n\
  if [ \"$prev\" = \"-f\" ]; then pom=\"$a\"; fi\n\
  prev=\"$a\"\n\
done\n\
fdir=$(dirname \"$pom\")\n\
failed=0\n\
for m in \"$fdir\"/m*; do\n\
  [ -f \"$m/pom.xml\" ] || continue\n\
  if grep -q \"<artifactId>missing</artifactId>\" \"$m/pom.xml\"; then\n\
    echo \"[ERROR] Failed to execute goal: The following artifacts \
        could not be resolved: org.example:missing:jar:1.0-SNAPSHOT\" >&2\n\
    failed=1\n\
  else\n\
    printf 'The following files have been resolved:\
        \\n   org.example:good:jar:1.0:compile:{good_jar}\\n' \
        > \"$m/deps.txt\"\n\
  fi\n\
done\n\
exit $failed\n\
;;\n\
  *dependency:tree*)\n\
exit 1\n\
;;\n\
  *process-test-sources*)\n\
exit 0\n\
;;\n\
esac\n\
exit 0\n",
            canon = canon.display(),
            calls_log = calls_log.display(),
            good_jar = good_jar.display(),
        ),
    )
    .unwrap();
    let options = SyncOptions::new(root.to_path_buf());
    let project = sync_maven(root, &options).unwrap();
    let app = project.modules.iter().find(|m| m.id == ":app").unwrap();
    assert!(
        app.module_deps
            .iter()
            .any(|d| d.id == ":core" && d.compilation.is_none()),
        "app must depend on :core main via effective-POM fallback, got {:?}",
        app.module_deps
    );
    assert!(
        app.module_deps
            .iter()
            .any(|d| d.id == ":core" && d.compilation.as_deref() == Some("test")),
        "app must depend on :core test-jar via effective-POM fallback, got {:?}",
        app.module_deps
    );
    assert!(
        project
            .jar_pool
            .iter()
            .any(|j| j.path == good_jar.to_string_lossy()),
        "app must receive external good jar alongside missing snapshot, got {:?}",
        project.jar_pool
    );
    let log = std::fs::read_to_string(&calls_log).unwrap();
    assert_eq!(log.lines().count(), 2, "{log}");
    assert_eq!(
        app.unresolved_dependencies,
        ["org.example:missing:1.0-SNAPSHOT"]
    );
}

/// One module of an effective-POM fixture: its artifact and the
/// `<dependency>` elements it declares.
#[cfg(unix)]
struct FixtureModule<'a> {
    artifact: &'a str,
    dependencies: String,
    /// Its `<dependencyManagement>` entries, as `<dependency>` elements.
    managed: String,
}

/// A dependency element on `org.example` (or on the reactor's `x` group).
#[cfg(unix)]
fn dependency(group: &str, artifact: &str, kind: &str, scope: &str) -> String {
    format!(
        "<dependency><groupId>{group}</groupId><artifactId>{artifact}</artifactId>\
         <version>1.0</version><type>{kind}</type><scope>{scope}</scope></dependency>\n"
    )
}

/// What the fake fallback run reports for the synthetic child of `artifact`:
/// the lines `dependency:list` writes, or none and a resolution error.
#[cfg(unix)]
#[derive(Clone)]
enum Resolution {
    Lists(&'static str, Vec<String>),
    /// As `Lists`, for the child whose management pins `artifact:version`.
    Pinned(&'static str, &'static str, Vec<String>),
    Fails(&'static str),
}

/// A Maven project whose `help:effective-pom` run fails after writing the
/// model, so every module's classpath comes from the effective-POM fallback,
/// whose Maven run answers as `resolutions` say. `None` as the fallback's
/// answer makes the run itself fail.
#[cfg(unix)]
fn fallback_project(
    modules: &[FixtureModule],
    resolutions: Option<&[Resolution]>,
) -> (tempfile::TempDir, ProjectConfig) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let listed: String = modules
        .iter()
        .map(|m| format!("<module>{}</module>", m.artifact))
        .collect();
    std::fs::write(
        root.join("pom.xml"),
        format!("<project><modules>{listed}</modules></project>"),
    )
    .unwrap();
    let canon = root.canonicalize().unwrap();
    let mut effective = String::new();
    for m in modules {
        let artifact = m.artifact;
        std::fs::create_dir_all(root.join(artifact).join("src/main/java")).unwrap();
        std::fs::create_dir_all(root.join(artifact).join("src/test/java")).unwrap();
        effective.push_str(&format!(
            "<project>\n<groupId>x</groupId><artifactId>{artifact}</artifactId>\
             <version>1.0</version>\n<build>\n\
             <directory>{canon}/{artifact}/target</directory>\n\
             <sourceDirectory>{canon}/{artifact}/src/main/java</sourceDirectory>\n\
             <testSourceDirectory>{canon}/{artifact}/src/test/java</testSourceDirectory>\n\
             <plugins><plugin><artifactId>maven-compiler-plugin</artifactId><executions>\n\
             <execution><id>default-compile</id><goals><goal>compile</goal></goals></execution>\n\
             <execution><id>default-testCompile</id><goals><goal>testCompile</goal></goals></execution>\n\
             </executions></plugin></plugins>\n</build>\n{}<dependencies>\n{}</dependencies>\n\
             </project>\n",
            if m.managed.is_empty() {
                String::new()
            } else {
                format!("<dependencyManagement><dependencies>{}</dependencies></dependencyManagement>", m.managed)
            },
            m.dependencies,
            canon = canon.display(),
        ));
    }
    use std::fmt::Write as _;
    use vlie_core::ProcessOutput;
    use vlie_test_mocks::MockProcessRunner;
    let process = MockProcessRunner::new();
    let program = canon.join("mvnw");
    vlie_test_support::write_executable(&program, "").unwrap();
    let resolutions = resolutions.map(<[Resolution]>::to_vec);
    process.script_with(program, move |request| {
        let cwd = request.current_dir.as_ref().unwrap();
        let args = &request.args;
        if args.iter().any(|arg| arg == "help:effective-pom") {
            let path = args.iter().find_map(|arg| arg.to_str()?.strip_prefix("-Doutput=")).unwrap();
            std::fs::write(path, format!("<projects>{effective}</projects>"))?;
            return Ok(ProcessOutput { success: false, code: Some(1), stdout: Vec::new(), stderr: Vec::new() });
        }
        if !args.iter().any(|arg| arg.to_string_lossy().contains("fallback-reactor")) {
            return Ok(ProcessOutput { success: true, code: Some(0), stdout: Vec::new(), stderr: Vec::new() });
        }
        let Some(resolutions) = &resolutions else {
            return Ok(ProcessOutput { success: false, code: Some(1), stdout: Vec::new(), stderr: Vec::new() });
        };
        let pom = args.windows(2).find(|pair| pair[0] == "-f").map(|pair| Path::new(&pair[1])).unwrap();
        assert_eq!(pom, cwd.join(".vlie/fallback-reactor/pom.xml"));
        let mut errors = String::new();
        for entry in std::fs::read_dir(pom.parent().unwrap())? {
            let child = entry?.path();
            if !child.is_dir() {
                continue;
            }
            let xml = std::fs::read_to_string(child.join("pom.xml"))?;
            let doc = roxmltree::Document::parse(&xml).unwrap();
            let project = doc.root_element();
            let direct = project.children().find(|node| node.has_tag_name("dependencies")).unwrap();
            let direct_artifact = direct.descendants().find(|node| node.has_tag_name("artifactId")).and_then(|node| node.text()).unwrap();
            for resolution in resolutions {
                let report = match resolution {
                    Resolution::Lists(artifact, lines) if direct_artifact == *artifact => Some(lines),
                    Resolution::Pinned(artifact, pin, lines) if direct_artifact == *artifact => {
                        let (pinned, version) = pin.split_once(':').unwrap();
                        let matches = project.children().filter(|node| node.has_tag_name("dependencyManagement"))
                            .flat_map(|node| node.descendants()).filter(|node| node.has_tag_name("dependency"))
                            .any(|dependency| {
                                let text = |tag| dependency.children().find(|node| node.has_tag_name(tag)).and_then(|node| node.text());
                                text("artifactId") == Some(pinned) && text("version") == Some(version)
                            });
                        matches.then_some(lines)
                    }
                    Resolution::Fails(artifact) if direct_artifact == *artifact => {
                        writeln!(errors, "[ERROR] Failed on project {}: Could not find artifact org.example:child:jar:1.0", child.file_name().unwrap().to_string_lossy()).unwrap();
                        None
                    }
                    _ => None,
                };
                if let Some(lines) = report {
                    let report = format!("The following files have been resolved:\n{}\n", lines.join("\n"));
                    std::fs::write(child.join("deps.txt"), report)?;
                }
            }
        }
        Ok(ProcessOutput { success: errors.is_empty(), code: Some(if errors.is_empty() { 0 } else { 1 }), stdout: Vec::new(), stderr: errors.into_bytes() })
    });
    let (project, _) = super::fixture::sync_model_with_process(
        &dir,
        &SyncOptions::new(root.to_path_buf()),
        &process,
    );
    (dir, project)
}

/// The archive paths a module's compilation takes on its classpath.
#[cfg(unix)]
fn classpath(project: &ProjectConfig, module: &str, compilation: &str) -> Vec<PathBuf> {
    let module = project
        .modules
        .iter()
        .find(|m| m.id == format!(":{module}"))
        .unwrap();
    let compilation = module
        .compilations
        .iter()
        .find(|c| c.name == compilation)
        .unwrap();
    module.compilation_archives(project, compilation)
}

/// A `pom`-type dependency contributes the dependencies it declares and not
/// its own descriptor, and a `provided` dependency contributes its transitives
/// to the compile classpath. A `test`-scoped `pom` dependency reaches only
/// the test classpath.
#[cfg(unix)]
#[test]
fn effective_pom_fallback_follows_pom_type_and_provided_transitives() {
    let jars = tempfile::tempdir().unwrap();
    let canon = jars.path().canonicalize().unwrap();
    let base = archive(&canon, false);
    let jar = |name: &str| {
        let path = canon.join(name);
        std::fs::copy(&base, &path).unwrap();
        path
    };
    let (unix_common, svm, graal, testkit) = (
        jar("unix-common.jar"),
        jar("svm.jar"),
        jar("graal-sdk.jar"),
        jar("testkit.jar"),
    );
    let descriptor = canon.join("unix-core.pom");
    std::fs::write(&descriptor, "<project/>").unwrap();
    let list = |kind: &str, artifact: &str, scope: &str, path: &Path| {
        format!(
            "org.example:{artifact}:{kind}:1.0:{scope}:{}",
            path.display()
        )
    };
    let (_dir, project) = fallback_project(
        &[FixtureModule {
            managed: String::new(),
            artifact: "app",
            dependencies: [
                dependency("org.example", "unix-core", "pom", "compile"),
                dependency("org.example", "svm", "jar", "provided"),
                dependency("org.example", "testing", "pom", "test"),
            ]
            .concat(),
        }],
        Some(&[
            Resolution::Lists(
                "unix-core",
                vec![
                    list("pom", "unix-core", "compile", &descriptor),
                    list("jar", "unix-common", "compile", &unix_common),
                ],
            ),
            Resolution::Lists(
                "svm",
                vec![
                    list("jar", "svm", "compile", &svm),
                    list("jar", "graal-sdk", "compile", &graal),
                ],
            ),
            Resolution::Lists(
                "testing",
                vec![
                    list("pom", "testing", "compile", &descriptor),
                    list("jar", "testkit", "compile", &testkit),
                ],
            ),
        ]),
    );
    let main = classpath(&project, "app", "main");
    for expected in [&unix_common, &svm, &graal] {
        assert!(
            main.contains(expected),
            "{expected:?} missing from {main:?}"
        );
    }
    assert!(
        !main.contains(&descriptor) && !main.contains(&testkit),
        "{main:?}"
    );
    let test = classpath(&project, "app", "test");
    assert!(test.contains(&testkit), "{test:?}");
    assert!(!test.contains(&descriptor), "{test:?}");
    assert!(
        !project
            .jar_pool
            .iter()
            .any(|j| j.path == descriptor.to_string_lossy()),
        "{:?}",
        project.jar_pool
    );
    let app = project.modules.iter().find(|m| m.id == ":app").unwrap();
    assert!(app.unresolved_dependencies.is_empty());
}

/// A `pom`-type dependency one of whose children does not resolve, or whose
/// resolution never ran, is reported unresolved and never puts its
/// descriptor on the classpath (REQ-8661).
#[cfg(unix)]
#[test]
fn an_unresolved_pom_type_dependency_is_reported() {
    let module = || {
        [FixtureModule {
            managed: String::new(),
            artifact: "app",
            dependencies: dependency("org.example", "unix-core", "pom", "compile"),
        }]
    };
    let failed_child = Resolution::Fails("unix-core");
    for resolutions in [Some(std::slice::from_ref(&failed_child)), None] {
        let (_dir, project) = fallback_project(&module(), resolutions);
        let app = project.modules.iter().find(|m| m.id == ":app").unwrap();
        assert_eq!(
            app.unresolved_dependencies,
            ["org.example:unix-core:pom:1.0"]
        );
        assert!(
            project.jar_pool.iter().all(|j| !j.path.ends_with(".pom")),
            "{:?}",
            project.jar_pool
        );
    }
}

/// A reactor module of `pom` type, taken directly or through another module,
/// contributes the dependencies it declares and no output directory.
#[cfg(unix)]
#[test]
fn a_pom_type_reactor_sibling_contributes_its_dependencies_only() {
    let jars = tempfile::tempdir().unwrap();
    let canon = jars.path().canonicalize().unwrap();
    let lib = archive(&canon, false);
    let (_dir, project) = fallback_project(
        &[
            FixtureModule {
                managed: String::new(),
                artifact: "bom",
                dependencies: dependency("org.example", "lib", "jar", "compile"),
            },
            FixtureModule {
                managed: String::new(),
                artifact: "mid",
                dependencies: dependency("x", "bom", "pom", "compile"),
            },
            FixtureModule {
                managed: String::new(),
                artifact: "direct",
                dependencies: dependency("x", "bom", "pom", "compile"),
            },
            FixtureModule {
                managed: String::new(),
                artifact: "nested",
                dependencies: dependency("x", "mid", "jar", "compile"),
            },
        ],
        Some(&[Resolution::Lists(
            "lib",
            vec![format!("org.example:lib:jar:1.0:compile:{}", lib.display())],
        )]),
    );
    for name in ["direct", "nested", "mid"] {
        let module = project
            .modules
            .iter()
            .find(|m| m.id == format!(":{name}"))
            .unwrap();
        assert!(
            classpath(&project, name, "main").contains(&lib),
            "{name} lacks the pom module's dependency"
        );
        assert!(
            module.module_deps.iter().all(|d| d.id != ":bom"),
            "{name} depends on the pom module's output: {:?}",
            module.module_deps
        );
    }
}

/// A coordinate's transitives resolve under the management of the module
/// that declares it: two modules pinning the same artifact to different
/// versions each get their own.
#[cfg(unix)]
#[test]
fn transitives_resolve_under_each_modules_own_management() {
    let jars = tempfile::tempdir().unwrap();
    let canon = jars.path().canonicalize().unwrap();
    let base = archive(&canon, false);
    let jar = |name: &str| {
        let path = canon.join(name);
        std::fs::copy(&base, &path).unwrap();
        path
    };
    let (top, old, new) = (jar("top.jar"), jar("lib-1.jar"), jar("lib-2.jar"));
    let line = |artifact: &str, version: &str, path: &Path| {
        format!(
            "org.example:{artifact}:jar:{version}:compile:{}",
            path.display()
        )
    };
    let module = |artifact, version| FixtureModule {
        artifact,
        dependencies: dependency("org.example", "top", "jar", "compile"),
        managed: format!(
            "<dependency><groupId>org.example</groupId><artifactId>lib</artifactId>\
             <version>{version}</version></dependency>"
        ),
    };
    let (_dir, project) = fallback_project(
        &[module("one", "1.0"), module("two", "2.0")],
        Some(&[
            Resolution::Pinned(
                "top",
                "lib:1.0",
                vec![line("top", "1.0", &top), line("lib", "1.0", &old)],
            ),
            Resolution::Pinned(
                "top",
                "lib:2.0",
                vec![line("top", "1.0", &top), line("lib", "2.0", &new)],
            ),
        ]),
    );
    let one = classpath(&project, "one", "main");
    let two = classpath(&project, "two", "main");
    assert!(one.contains(&old) && !one.contains(&new), "{one:?}");
    assert!(two.contains(&new) && !two.contains(&old), "{two:?}");
}
