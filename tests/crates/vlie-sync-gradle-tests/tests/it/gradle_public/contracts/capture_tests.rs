// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The capture of builds whose compile tasks run on other JDKs than the
//! sync's, through real Gradle.

use std::path::{Path, PathBuf};

use vlie_test_support::lacks;

use vlie_sync_core::capture::{CaptureKit, CapturedModel, load_captured};
use vlie_sync_core::options::SyncOptions;
use vlie_test_support::installed_jdk;

/// `gradle` and the three JDKs these tests compile with: the one the sync
/// runs on, one past the change of javac's diagnostic handler in JDK 26, and
/// one older than the plugin. `None`, once reported, where one is missing.
fn jdks() -> Option<(PathBuf, PathBuf, PathBuf)> {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return None;
    }
    let own = std::env::var_os("JAVA_HOME").map(PathBuf::from);
    let new = installed_jdk(27, vlie_runtime::jdk_feature_version);
    let old = installed_jdk(11, vlie_runtime::jdk_feature_version);
    if lacks("a JDK (JAVA_HOME)", own.is_some())
        || lacks("JDK 27 (VLIE_TEST_JDK_27)", new.is_some())
        || lacks("JDK 11 (VLIE_TEST_JDK_11)", old.is_some())
    {
        return None;
    }
    Some((own?, new?, old?))
}

/// Syncs a build of one project per entry of `projects`, a name and what its
/// build script adds, with a kit built by `sync_jdk`. Each project's one
/// class draws `rawtypes`, and Gradle knows the JDKs in `installed` alone. A
/// sync compiles only source sets with a processor path, so each has one, in
/// which there is no processor.
fn capture(sync_jdk: &Path, installed: &[&Path], projects: &[(&str, String)]) -> CapturedModel {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |path: String, text: &str| {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let mut settings = "rootProject.name = 'p'\n".to_owned();
    for (name, script) in projects {
        settings.push_str(&format!("include '{name}'\n"));
        write(
            format!("{name}/build.gradle"),
            &format!(
                "plugins {{ id 'java' }}\n\
                 dependencies {{ annotationProcessor files(rootProject.file('processors')) }}\n\
                 tasks.withType(JavaCompile) {{ options.compilerArgs << '-Xlint:rawtypes' }}\n\
                 {script}\n"
            ),
        );
        write(
            format!("{name}/src/main/java/p/Raw.java"),
            "package p;\n\nclass Raw {\n    java.util.List raw;\n}\n",
        );
    }
    write("settings.gradle".into(), &settings);
    let homes: Vec<String> = installed.iter().map(|h| h.display().to_string()).collect();
    write(
        "gradle.properties".into(),
        &format!(
            "org.gradle.java.installations.auto-detect=false\n\
             org.gradle.java.installations.auto-download=false\n\
             org.gradle.java.installations.paths={}\n",
            homes.join(",").replace('\\', "/")
        ),
    );

    let mut options = SyncOptions::new(root.clone())
        .offline_if(true)
        .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted);
    options.capture = Some(CaptureKit::prepare(sync_jdk, &options).unwrap());
    super::sync_gradle_full(&root, &options).unwrap();
    load_captured(&root).expect("no captured.json")
}

/// The keys captured in the project `name`.
fn keys<'a>(captured: &'a CapturedModel, name: &str) -> Vec<&'a str> {
    captured
        .compilations
        .iter()
        .filter(|c| c.module.as_deref() == Some(format!(":{name}").as_str()))
        .flat_map(|c| &c.diagnostics)
        .map(|d| d.key.as_str())
        .collect()
}

fn toolchain(feature: u32) -> String {
    format!("java {{ toolchain {{ languageVersion = JavaLanguageVersion.of({feature}) }} }}")
}

/// `path` as a Groovy string, in which a backslash would begin an escape.
fn groovy(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\\', "/"))
}

/// Sets `option` of the fork of each compile task to `path`, and whether the
/// tasks fork.
fn fork_options(fork: bool, option: &str, path: &Path) -> String {
    let path = groovy(path);
    let value = match option {
        "javaHome" => format!("new File({path})"),
        _ => path,
    };
    format!(
        "tasks.withType(JavaCompile) {{\n\
         \x20   options.fork = {fork}\n\
         \x20   options.forkOptions.{option} = {value}\n\
         }}"
    )
}

/// REQ-6950: each task is captured with a plugin built by the JDK its javac
/// comes from, whether a toolchain, or a fork's own home or `javac` command,
/// chose it. A home set without a fork chooses nothing. A JDK too old for the
/// plugin compiles as the build defines it, and the reason is
/// stated once.
#[test]
fn each_gradle_compile_is_captured_with_a_plugin_of_its_own_jdk() {
    let Some((own, new, old)) = jdks() else {
        return;
    };
    let javac = new
        .join("bin")
        .join(format!("javac{}", std::env::consts::EXE_SUFFIX));
    // Gradle chooses the compiler by `javaHome` where a fork names both, and
    // rejects an `executable` of another JDK.
    let both = [
        fork_options(true, "javaHome", &new),
        fork_options(true, "executable", &javac),
    ];
    let captured = capture(
        &own,
        &[&own, &new, &old],
        &[
            ("same", String::new()),
            ("toolchain", toolchain(27)),
            ("home", fork_options(true, "javaHome", &new)),
            ("command", fork_options(true, "executable", &javac)),
            ("both", both.join("\n")),
            ("unforked", fork_options(false, "javaHome", &new)),
            ("old", toolchain(11)),
            ("older", toolchain(11)),
        ],
    );

    for name in ["same", "toolchain", "home", "command", "both", "unforked"] {
        assert_eq!(
            keys(&captured, name),
            ["compiler.warn.raw.class.use"],
            "{name}: {captured:?}"
        );
    }
    for name in ["old", "older"] {
        assert!(keys(&captured, name).is_empty(), "{captured:?}");
    }
    let [reason] = captured.off.as_slice() else {
        panic!("{:?}", captured.off);
    };
    assert!(
        reason.contains("is version 11") && reason.contains(&*old.to_string_lossy()),
        "{reason}"
    );
    assert!(captured.report().is_some_and(|r| r.contains(reason)));
}

/// REQ-6950: the same from the newer side: a sync on JDK 27 captures what an
/// older JDK compiles.
#[test]
fn a_sync_on_a_newer_jdk_captures_a_gradle_compile_on_an_older_one() {
    let Some((own, new, _)) = jdks() else {
        return;
    };
    let captured = capture(&new, &[&own, &new], &[("app", String::new())]);
    assert_eq!(keys(&captured, "app"), ["compiler.warn.raw.class.use"]);
    assert_eq!(captured.off, Vec::<String>::new());
}

/// REQ-6950: whatever goes wrong between a compile task and the sync, the
/// task compiles as the build defines it: the capture directory is gone, or
/// the answer is no plugin or no JSON.
#[test]
fn a_failed_request_for_a_plugin_never_fails_the_compile() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |path: &str, text: &str| {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("settings.gradle", "rootProject.name = 'p'\n");
    write(
        "build.gradle",
        "plugins { id 'java' }\n\
         dependencies { annotationProcessor files('processors') }\n",
    );
    write("src/main/java/p/A.java", "package p;\n\nclass A {}\n");
    let script = super::bundled_gradle_init_script().unwrap();
    let options = SyncOptions::new(root.clone());

    for answer in [None, Some("null"), Some("] no JSON")] {
        let kit = CaptureKit {
            home: PathBuf::new(),
            wrapper: PathBuf::new(),
            dir: root.join("capture"),
            jdk: PathBuf::new(),
        };
        let mut gradle = CaptureKit::apply_or_clear_request(
            Some(&kit),
            vlie_core::ProcessRequest::new("gradle"),
        )
        .command();
        super::configure_test_gradle_command(&mut gradle, &root);
        gradle
            .args(["--offline", "--init-script"])
            .arg(script.path())
            .arg("vlieGenerate")
            .current_dir(&root);
        let mut request = vlie_core::ProcessRequest {
            program: gradle.get_program().into(),
            args: gradle
                .get_args()
                .map(std::ffi::OsStr::to_os_string)
                .collect(),
            current_dir: gradle.get_current_dir().map(std::path::Path::to_path_buf),
            envs: Vec::new(),
            removed_envs: Vec::new(),
        };
        for (key, value) in gradle.get_envs() {
            request = match value {
                Some(value) => request.env(key, value),
                None => request.env_remove(key),
            };
        }
        let _ = std::fs::remove_dir_all(root.join("build"));
        let output = std::thread::scope(|scope| {
            if let Some(answer) = answer {
                kit.open().unwrap();
                let dir = &kit.dir;
                // Ends once the build asked, or fails the test by its limit.
                scope.spawn(move || {
                    let asked = || {
                        std::fs::read_dir(dir)
                            .unwrap()
                            .map(|entry| entry.unwrap().path())
                            .find(|path| path.extension().is_some_and(|x| x == "request"))
                    };
                    let request = loop {
                        match asked() {
                            Some(request) => break request,
                            None => std::thread::sleep(std::time::Duration::from_millis(20)),
                        }
                    };
                    let part = request.with_extension("written");
                    std::fs::write(&part, answer).unwrap();
                    std::fs::rename(part, request.with_extension("answer")).unwrap();
                });
            }
            vlie_sync_core::tool::run_request(
                &vlie_sync_core::tool::TimedProcessRunner::new(&options),
                &request,
                vlie_sync_core::BuildTool::Gradle,
                &options,
            )
            .unwrap()
        });
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.success, "{answer:?}: {stderr}");
        assert!(root.join("build/classes/java/main/p/A.class").is_file());
        if answer.is_some() {
            let told = kit
                .held()
                .iter()
                .any(|name| name.to_string_lossy().starts_with("off-"));
            assert!(told, "{answer:?}: {stderr}");
            kit.discard();
        }
    }
}
