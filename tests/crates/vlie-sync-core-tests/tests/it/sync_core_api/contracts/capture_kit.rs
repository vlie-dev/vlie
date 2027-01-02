// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    #[cfg(unix)]
    use std::time::Duration;
    use std::{
        path::{Path, PathBuf},
        process::Command,
    };
    use vlie_sync_core::capture::CapturedModel;
    use vlie_sync_core::config::ProjectConfig;
    use vlie_sync_core::{SyncOptions, capture::kit::*};

    /// Each `-J` option of the command line reaches `java` as one argument
    /// ahead of the plugin's class, a spaced one with its spaces kept, and
    /// no `*` expands; an argument file's `-J`, which javac rejects, is left
    /// to javac, and the build's arguments follow the class unchanged.
    #[cfg(unix)]
    #[test]
    fn the_shell_wrapper_passes_each_jvm_option_whole() {
        let dir = tempfile::tempdir().unwrap();
        let java_home = dir.path().join("jdk");
        std::fs::create_dir_all(java_home.join("bin")).unwrap();
        let java = java_home.join("bin/java");
        vlie_test_support::write_executable(
            &java,
            "#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done\n",
        )
        .unwrap();
        // A file a `*` would expand to, were it expanded.
        std::fs::write(dir.path().join("glob-bait"), "").unwrap();
        let argfile = dir.path().join("args");
        std::fs::write(
            &argfile,
            "-d out\n\"-J-Dspaced=a b\" -J-Dstar=*\nSrc.java\n",
        )
        .unwrap();
        let wrapper = dir.path().join("javac");
        write_wrapper(&wrapper, &java_home, Path::new("/capture home")).unwrap();
        let output = Command::new(&wrapper)
            .current_dir(dir.path())
            .env("VLIE_CAPTURE_DIR", "/cap")
            .arg("-J-Xmx1g")
            .arg("-J-Dspaced=a b")
            .arg("-J-Dfile.encoding=UTF-8")
            .arg("*")
            .arg(format!("@{}", argfile.display()))
            .output()
            .unwrap();
        let args: Vec<String> = String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect();
        let class = args.iter().position(|a| a == "VlieCapture").unwrap();
        let jvm = &args[..class];
        assert!(jvm.contains(&"-Xmx1g".to_string()));
        assert!(jvm.contains(&"-Dspaced=a b".to_string()));
        assert!(jvm.contains(&"-Dfile.encoding=UTF-8".to_string()));
        assert!(!jvm.iter().any(|a| a.starts_with("-Dstar")));
        assert!(jvm.contains(&"-Dvlie.capture.dir=/cap".to_string()));
        assert!(jvm.contains(&"/capture home".to_string()));
        assert_eq!(
            &args[class + 1..],
            [
                "-J-Xmx1g",
                "-J-Dspaced=a b",
                "-J-Dfile.encoding=UTF-8",
                "*",
                &format!("@{}", argfile.display())
            ]
        );
    }

    /// The Windows wrapper splits none of its arguments, because `cmd.exe`
    /// would split `-J-Dfile.encoding=UTF-8` at its `=`: it hands them on
    /// whole and asks the plugin's `main` to start the JVM their `-J`
    /// options configure.
    #[test]
    fn the_batch_wrapper_hands_its_arguments_on_whole() {
        let text = BATCH.text(
            Path::new(r"C:\100%\bin\java"),
            Path::new(r"C:\cache\classes"),
            r"C:\current sync\capture",
        );
        assert!(!text.contains("for %%"), "{text}");
        assert!(!text.contains("shift"), "{text}");
        assert!(
            text.contains(r#"-Dvlie.capture.dir="C:\current sync\capture""#),
            "{text}"
        );
        assert!(!text.contains("%VLIE_CAPTURE_DIR%"), "{text}");
        assert_eq!(text.matches("%*").count(), 1, "{text}");
        assert!(text.contains(r#""C:\100%%\bin\java""#), "{text}");
        assert!(
            text.contains("-Dvlie.capture.relaunch=true")
                && text.contains(r#"-cp "C:\cache\classes" VlieCapture %*"#),
            "{text}"
        );
    }

    /// A JDK at `home` of `version` whose javac runs `javac`.
    #[cfg(unix)]
    fn fake_jdk(home: &Path, version: &str, javac: &str) {
        std::fs::create_dir_all(home.join("bin")).unwrap();
        std::fs::write(
            home.join("release"),
            format!("JAVA_VERSION=\"{version}\"\n"),
        )
        .unwrap();
        vlie_test_support::write_executable(
            home.join("bin/javac"),
            format!("#!/bin/sh\n{javac}\n"),
        )
        .unwrap();
    }

    /// A JDK upgraded in place keeps its path, but its javac may refuse the
    /// plugin the version before it built, so it gets one of its own.
    #[cfg(unix)]
    #[test]
    fn a_jdk_upgraded_in_place_gets_its_own_plugin() {
        let tmp = tempfile::tempdir().unwrap();
        let (jdk, cache) = (tmp.path().join("jdk"), tmp.path().join("cache"));
        let options = SyncOptions::new(PathBuf::new());
        let kit = || CaptureKit::cached(&cache, &jdk, tmp.path().join("dir"), &options).unwrap();
        fake_jdk(&jdk, "25.0.1", "exit 0");
        let before = kit();
        assert_eq!(kit(), before, "an unchanged JDK reuses its plugin");
        fake_jdk(&jdk, "26", "exit 0");
        assert_ne!(kit().home, before.home);
    }

    /// A JDK that gives no plugin says why: its version, or what its javac
    /// reported, and nothing half built stays in the cache.
    #[cfg(unix)]
    #[test]
    fn a_jdk_without_a_plugin_says_why() {
        let tmp = tempfile::tempdir().unwrap();
        let (jdk, cache) = (tmp.path().join("jdk"), tmp.path().join("cache"));
        let reason = |options: &SyncOptions| {
            CaptureKit::cached(&cache, &jdk, tmp.path().join("dir"), options)
                .unwrap_err()
                .to_string()
        };
        let options = SyncOptions::new(PathBuf::new());
        fake_jdk(&jdk, "1.8.0_402", "touch ran; exit 0");
        let old = reason(&options);
        assert!(old.contains("JDK 17 or later"), "{old}");
        assert!(old.contains("is version 8"), "{old}");
        fake_jdk(&jdk, "unknown", "exit 0");
        let unknown = reason(&options);
        assert!(unknown.contains("isn't known"), "{unknown}");
        fake_jdk(&jdk, "25", "echo; echo 'error: no such module' >&2; exit 1");
        let failed = reason(&options);
        assert!(failed.ends_with("error: no such module"), "{failed}");
        fake_jdk(&jdk, "25", "exec sleep 600");
        let hung = reason(&options.timeout(Duration::from_millis(200)));
        assert!(hung.contains("still running"), "{hung}");
        assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 0);
    }

    /// REQ-6950: the plugin builds with the javac on either side of the
    /// change of its diagnostic handler in JDK 26, records each diagnostic
    /// that javac prints and changes none of them: a lint warning, one whose
    /// lint javac knows only once it has read the file, the same in a source
    /// a round generates, and a processor's warning, with the processor.
    #[cfg(unix)]
    #[test]
    fn the_plugin_captures_on_either_side_of_jdk_26() {
        let own = std::env::var_os("JAVA_HOME").map(PathBuf::from);
        let new = vlie_test_support::installed_jdk(27, vlie_runtime::jdk_feature_version);
        if vlie_test_support::lacks("a JDK (JAVA_HOME)", own.is_some())
            || vlie_test_support::lacks("JDK 27 (VLIE_TEST_JDK_27)", new.is_some())
        {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = |name: &str| tmp.path().join(name);
        let write = |name: &str, text: &str| {
            std::fs::create_dir_all(path(name).parent().unwrap()).unwrap();
            std::fs::write(path(name), text).unwrap();
        };
        write(
            "proc/Complain.java",
            "import java.util.Set;\n\
             import javax.annotation.processing.*;\n\
             import javax.lang.model.SourceVersion;\n\
             import javax.lang.model.element.*;\n\
             @SupportedAnnotationTypes(\"*\")\n\
             public class Complain extends AbstractProcessor {\n\
             \x20   private boolean ran;\n\
             \x20   public boolean process(\n\
             \x20           Set<? extends TypeElement> types, RoundEnvironment env) {\n\
             \x20       if (ran) return false;\n\
             \x20       ran = true;\n\
             \x20       var filer = processingEnv.getFiler();\n\
             \x20       try (var out = filer.createSourceFile(\"Gen\").openWriter()) {\n\
             \x20           out.write(\"/** Dangling. */ /** Doc. */ class Gen {}\");\n\
             \x20       } catch (java.io.IOException e) {\n\
             \x20           throw new java.io.UncheckedIOException(e);\n\
             \x20       }\n\
             \x20       for (Element e : env.getRootElements()) {\n\
             \x20           String text = \"seen \" + e.getSimpleName();\n\
             \x20           processingEnv.getMessager().printWarning(text, e);\n\
             \x20       }\n\
             \x20       return false;\n\
             \x20   }\n\
             \x20   public SourceVersion getSupportedSourceVersion() {\n\
             \x20       return SourceVersion.latest();\n\
             \x20   }\n\
             }\n",
        );
        write(
            "proc/META-INF/services/javax.annotation.processing.Processor",
            "Complain\n",
        );
        write(
            "A.java",
            "/** Dangling. */ /** Doc. */ class A {\n    java.util.List raw;\n}\n",
        );
        let own = own.unwrap();
        let ran = |command: &mut Command| {
            let output = command.output().unwrap();
            assert!(output.status.success(), "{output:?}");
            String::from_utf8_lossy(&output.stderr).into_owned()
        };
        ran(Command::new(own.join("bin/javac"))
            .arg("-d")
            .arg(path("proc"))
            .arg(path("proc/Complain.java")));

        let options = SyncOptions::new(PathBuf::new());
        for (home, processes) in [&own, &new.unwrap()]
            .into_iter()
            .flat_map(|home| [(home, true), (home, false)])
        {
            let kit = CaptureKit::prepare(home, &options).unwrap();
            let compile = |javac: &Path| {
                let out = path("out");
                let _ = std::fs::remove_dir_all(&out);
                std::fs::create_dir(&out).unwrap();
                let mut command = CaptureKit::apply_or_clear_request(
                    Some(&kit),
                    vlie_core::ProcessRequest::new(javac),
                )
                .command();
                command.args(["-Xlint:rawtypes,dangling-doc-comments", "-d"]);
                command.arg(&out);
                if processes {
                    command.arg("-processorpath").arg(path("proc"));
                }
                ran(command.arg(path("A.java")))
            };
            let plain = compile(&home.join("bin/javac"));
            let printed = compile(&kit.wrapper);
            assert_eq!(printed, plain, "{}", home.display());

            let lines: Vec<serde_json::Value> = std::fs::read_dir(&kit.dir)
                .unwrap()
                .map(|entry| std::fs::read_to_string(entry.unwrap().path()).unwrap())
                .flat_map(|text| text.lines().map(str::to_owned).collect::<Vec<_>>())
                .map(|line| serde_json::from_str(&line).unwrap())
                .collect();
            let captured = |key: &str| lines.iter().filter(|line| line["key"] == key).count();
            let dangling = printed.matches("[dangling-doc-comments]").count();
            assert_eq!(captured("compiler.warn.raw.class.use"), 1, "{lines:?}");
            assert_eq!(captured("compiler.warn.dangling.doc.comment"), dangling);
            assert!(processes || dangling == 1, "{printed}");
            let by_processor = lines.iter().filter(|line| line["processor"] == "Complain");
            assert_eq!(by_processor.count(), usize::from(processes), "{lines:?}");
            kit.discard();
        }
    }

    /// Two syncs of one process never share a capture directory, however
    /// close they start, and no other user reads what a compiler quoted.
    #[test]
    fn a_capture_directory_is_unique_and_private() {
        let names: std::collections::BTreeSet<String> = (0..1000).map(|_| unique_name()).collect();
        assert_eq!(names.len(), 1000);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let tmp = tempfile::tempdir().unwrap();
            let kit = CaptureKit {
                home: PathBuf::new(),
                wrapper: PathBuf::new(),
                dir: tmp.path().join("capture"),
                jdk: PathBuf::new(),
            };
            kit.open().unwrap();
            let mode = std::fs::metadata(&kit.dir).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
            kit.open().unwrap();
            kit.discard();
            assert!(!kit.dir.exists());
        }
    }

    /// The JDKs the environment names, one per feature version.
    fn environment_jdks() -> Vec<(Option<u32>, PathBuf)> {
        let mut jdks: Vec<(Option<u32>, PathBuf)> = ["JAVA_HOME", "VLIE_TEST_JDK_27"]
            .iter()
            .filter_map(std::env::var_os)
            .map(PathBuf::from)
            .map(|home| (vlie_runtime::jdk_feature_version(&home), home))
            .collect();
        jdks.dedup_by_key(|(version, _)| *version);
        jdks
    }

    /// Compiles a class that uses a deprecated method and returns a `String`
    /// as an `int` with the javac of `runner`, under the plugin of `kit`.
    fn capture_compile(runner: &Path, kit: &CaptureKit) -> CapturedModel {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let source = root.join("A.java");
        std::fs::write(
            &source,
            "class A {\n    int f() {\n        new Thread().getId();\n        \
             return \"\";\n    }\n}\n",
        )
        .unwrap();
        let mut javac = CaptureKit::apply_or_clear_request(
            Some(kit),
            vlie_core::ProcessRequest::new(runner.join("bin").join("javac")),
        )
        .command();
        for export in EXPORTS {
            javac.arg(format!("-J--add-exports={export}"));
        }
        let output = javac
            .args(["-Xlint:deprecation", "-cp"])
            .arg(&kit.home)
            .arg("-d")
            .arg(root.join("out"))
            .arg(&source)
            .output()
            .unwrap();
        // The compile fails on the `return`, as it does without the plugin.
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let config: ProjectConfig =
            serde_json::from_str(r#"{"version": 1, "modules": []}"#).unwrap();
        vlie_sync_core::capture::collect(&root, &config, kit)
            .unwrap()
            .expect("no capture written")
    }

    /// REQ-6930: the plugin records errors and lint warnings with javac on
    /// either side of the change of its diagnostic handler in javac 26.
    #[test]
    fn each_jdks_javac_diagnostics_are_captured() {
        let jdks = environment_jdks();
        if vlie_test_support::lacks("a JDK (JAVA_HOME)", !jdks.is_empty()) {
            return;
        }
        for (_, home) in jdks {
            let kit = CaptureKit::prepare(&home, &SyncOptions::new(PathBuf::new()))
                .expect("the capture plugin didn't build");
            let model = capture_compile(&home, &kit);
            let captured = format!("{model:?}");
            assert!(
                captured.contains("compiler.err.prob.found.req"),
                "{captured}"
            );
            assert!(
                captured.contains("compiler.warn.has.been.deprecated"),
                "{captured}"
            );
            let _ = std::fs::remove_dir_all(&kit.dir);
        }
    }

    /// A kit built with a JDK on the other side of that change turns itself
    /// off instead of failing the compile.
    #[test]
    fn a_plugin_built_for_another_handler_turns_itself_off() {
        let jdks = environment_jdks();
        for (built, home) in &jdks {
            for (runs, runner) in &jdks {
                if built.map(|v| v >= 26) == runs.map(|v| v >= 26) {
                    continue;
                }
                let kit = CaptureKit::prepare(home, &SyncOptions::new(PathBuf::new()))
                    .expect("the capture plugin didn't build");
                let report = capture_compile(runner, &kit)
                    .report()
                    .expect("the capture reads as on");
                assert!(report.contains("turned itself off"), "{report}");
                let _ = std::fs::remove_dir_all(&kit.dir);
            }
        }
    }
}
