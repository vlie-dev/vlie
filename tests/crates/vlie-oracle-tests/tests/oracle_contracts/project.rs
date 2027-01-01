// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::{
        collections::{BTreeMap, BTreeSet},
        fs,
        path::{Path, PathBuf},
    };
    use vlie_oracle::oracle::project::*;
    use vlie_oracle::oracle::{KeyMap, Level, javac::FullPathJavac, parse::ToolDiagnostic, report};
    use vlie_sync_dispatch::ProjectConfig;

    const JAVAC_25: Levels = Levels { min: 8, max: 25 };

    #[test]
    fn failed_and_unresolved_builds_are_reported_apart() {
        let model = project(
            r#"{"version": 2, "modules": [], "failed_builds": [
              {"path": "app", "error": "boom"},
              {"path": ".", "error": "module :a: 1", "unresolved_only": true}]}"#,
        );
        let (failed, unresolved) = split_builds(&model.failed_builds);
        assert_eq!(failed, BTreeMap::from([("app".into(), "boom".into())]));
        assert_eq!(
            unresolved,
            BTreeMap::from([(".".into(), "module :a: 1".into())])
        );
    }

    fn project(json: &str) -> ProjectConfig {
        serde_json::from_str(json).unwrap()
    }

    /// Two module ids that differ only in a separator write their classes
    /// apart, so neither reads the other's.
    #[test]
    fn module_ids_that_spell_alike_have_their_own_outputs() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        let module = |id: &str, root: &str| {
            touch(&p.join(root).join("A.java"));
            format!(
                r#"{{"id": "{id}",
                 "source_roots": [{{"path": "{root}", "kind": "source", "language": "java"}}],
                 "compilations": [{{"name": "main", "source_roots": ["{root}"], "scopes": ["compile"]}}]}}"#
            )
        };
        let config = project(&format!(
            r#"{{"version": 2, "modules": [{}, {}, {}]}}"#,
            module(":a:b", "x"),
            module(":a_b", "y"),
            module(":a/b", "z")
        ));

        let runs = plan(&config, p, &p.join("classes"), JAVAC_25);

        let outs: BTreeSet<&Path> = runs.iter().map(|r| r.out.as_path()).collect();
        assert_eq!(outs.len(), 3, "{outs:?}");
    }

    /// REQ-9808: a level javac 25 rejects compiles at the nearest one it
    /// accepts, and the run records the level the model named.
    #[test]
    fn a_level_javac_rejects_moves_to_the_nearest_it_accepts() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        for m in ["new", "old", "mid"] {
            touch(&p.join(format!("{m}/src/main/java/a/A.java")));
        }
        let config = project(
            r#"{"version": 2, "modules": [
              {"id": ":new", "source_roots": [{"path": "new/src/main/java", "kind": "source", "language": "java"}],
               "compilations": [{"name": "main", "source_roots": ["new/src/main/java"], "scopes": ["compile"], "java_source": 26}]},
              {"id": ":old", "source_roots": [{"path": "old/src/main/java", "kind": "source", "language": "java"}],
               "compiler": {"java_release": 7}},
              {"id": ":mid", "source_roots": [{"path": "mid/src/main/java", "kind": "source", "language": "java"}],
               "compiler": {"java_release": 17}}]}"#,
        );
        let runs = plan(&config, p, &p.join("classes"), JAVAC_25);
        let levels: Vec<_> = runs
            .iter()
            .map(|r| (r.name.as_str(), r.level, r.requested_level))
            .collect();
        assert_eq!(
            levels,
            [
                (":new:main", Some((25, false)), Some(26)),
                (":old:main", Some((8, true)), Some(7)),
                (":mid:main", Some((17, true)), None),
            ]
        );
        assert_eq!(Levels::of_version("25.0.5"), Some(JAVAC_25));
        assert_eq!(Levels::of_version("27"), Some(Levels { min: 8, max: 27 }));
    }

    fn touch(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }

    /// REQ-9789: a module compiles after the modules it depends on, with
    /// their main classes, both dependency forms and its own main classes
    /// for its tests.
    #[test]
    fn a_plan_compiles_each_module_after_its_dependencies() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        touch(&p.join("b/src/main/java/b/B.java"));
        touch(&p.join("b/src/test/java/b/BTest.java"));
        touch(&p.join("a/src/main/java/a/A.java"));
        touch(&p.join("lib/inline.jar"));
        touch(&p.join("lib/pooled.jar"));
        let config = project(&format!(
            r#"{{"version": 2, "build_system": "gradle",
              "jar_pool": [{{"id": "g:p:1", "group": "g", "artifact": "p", "version": "1", "path": "{pooled}", "scope": "compile"}}],
              "modules": [
                {{"id": ":b", "source_roots": [
                    {{"path": "b/src/main/java", "kind": "source", "language": "java"}},
                    {{"path": "b/src/test/java", "kind": "test", "language": "java"}}],
                  "dependency_refs": [{{"ref": 0, "scope": "compile"}}],
                  "module_deps": [{{"id": ":a", "scope": "compile"}}]}},
                {{"id": ":a", "source_roots": [
                    {{"path": "a/src/main/java", "kind": "source", "language": "java"}}],
                  "dependencies": [{{"id": "g:i:1", "group": "g", "artifact": "i", "version": "1", "path": "{inline}", "scope": "compile"}}]}}
              ]}}"#,
            pooled = p.join("lib/pooled.jar").display(),
            inline = p.join("lib/inline.jar").display(),
        ));
        let classes = p.join("classes");
        let runs = plan(&config, p, &classes, JAVAC_25);
        let names: Vec<&str> = runs.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, [":a:main", ":b:main", ":b:test"]);
        assert!(runs[0].path.contains(&p.join("lib/inline.jar")));
        assert!(runs[1].path.contains(&p.join("lib/pooled.jar")));
        assert!(runs[1].path.contains(&classes.join("a/main")));
        assert!(runs[2].path.contains(&classes.join("b/main")));
        assert!(runs.iter().all(|r| !r.modular));
    }

    /// A processor's warning the build's javac reported, as the sync
    /// captured it, is javac's line, and javac's own warnings in the
    /// capture are left to the runs, which report them themselves.
    #[test]
    fn a_captured_processor_diagnostic_is_a_javac_line() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        let file = p.join("core/Extension.java").display().to_string();
        fs::create_dir_all(p.join(".vlie")).unwrap();
        fs::write(
            p.join(".vlie/captured.json"),
            format!(
                r#"{{"version": 1, "compilations": [{{"module": ":core", "diagnostics": [
                    {{"key": "compiler.warn.proc.messager", "kind": "WARNING", "file": "{file}", "line": 75, "column": 9,
                      "message": "should be marked @Retention(RetentionPolicy.SOURCE)", "processor": "net.java.sezpoz.impl.Indexer"}},
                    {{"key": "compiler.warn.has.been.deprecated", "kind": "WARNING", "file": "{file}", "line": 80, "column": 1, "message": "x"}},
                    {{"key": "compiler.warn.proc.messager", "kind": "WARNING", "file": "/elsewhere/Other.java", "line": 1, "column": 1,
                      "message": "y", "processor": "p.P"}}]}}]}}"#
            ),
        )
        .unwrap();
        let files = BTreeSet::from([file.clone()]);
        let found: Vec<(String, u32, String)> = captured_processor_diagnostics(p, &files)
            .into_iter()
            .map(|d| (d.file, d.line, d.key))
            .collect();
        assert_eq!(
            found,
            [(file, 75, "compiler.warn.proc.messager".to_string())]
        );
    }

    /// A module with no Java source has no run, so a dependent's path names
    /// no directory of its classes, which javac would report missing.
    #[test]
    fn a_compilation_with_no_source_puts_no_class_directory_on_a_path() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        touch(&p.join("b/src/main/java/b/B.java"));
        fs::create_dir_all(p.join("a/src/main/java")).unwrap();
        let config = project(
            r#"{"version": 2, "build_system": "maven", "modules": [
                {"id": ":b", "source_roots": [{"path": "b/src/main/java", "kind": "source", "language": "java"}],
                 "module_deps": [{"id": ":a", "scope": "compile"}]},
                {"id": ":a", "source_roots": [{"path": "a/src/main/java", "kind": "source", "language": "java"}]}]}"#,
        );
        let classes = p.join("classes");
        let runs = plan(&config, p, &classes, JAVAC_25);
        let names: Vec<&str> = runs.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, [":b:main"]);
        assert!(!runs[0].path.contains(&classes.join("a/main")));
    }

    /// REQ-9789: the tree holding `module-info.java` compiles as its module,
    /// and its test tree on the class path without the descriptor.
    #[test]
    fn a_modular_main_tree_is_a_module_and_its_tests_are_not() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        touch(&p.join("src/main/java/module-info.java"));
        touch(&p.join("src/main/java/m/A.java"));
        touch(&p.join("src/test/java/m/ATest.java"));
        let config = project(
            r#"{"version": 2, "modules": [{"id": ":root", "source_roots": [
                {"path": "src/main/java", "kind": "source", "language": "java"},
                {"path": "src/test/java", "kind": "test", "language": "java"}]}]}"#,
        );
        let runs = plan(&config, p, &p.join("classes"), JAVAC_25);
        assert!(runs[0].modular);
        assert!(runs[0].sources.iter().any(|s| is_descriptor(s)));
        assert!(!runs[1].modular);
        assert!(runs[1].sources.iter().all(|s| !is_descriptor(s)));
        let args = javac_args(&runs[1], Setting::All, &Platform::Own, Path::new("f"));
        assert!(args.contains(&"-classpath".to_string()));
        assert!(args.contains(&"-Xlint:all".to_string()));
        let args = javac_args(&runs[0], Setting::Default, &Platform::Own, Path::new("f"));
        assert!(!args.contains(&"-Xlint:all".to_string()));
        // The build's own `-Xlint` options reach the run at javac's
        // defaults, and `-Xlint:all` overrides them (ADR-0670).
        let mut runs = runs;
        runs[1].flags = vec!["-Xlint:-options".to_string()];
        let lint = "-Xlint:-options".to_string();
        let args = javac_args(&runs[1], Setting::Default, &Platform::Own, Path::new("f"));
        assert!(args.contains(&lint));
        let args = javac_args(&runs[1], Setting::All, &Platform::Own, Path::new("f"));
        assert!(!args.contains(&lint));
    }

    /// REQ-9903: a compilation whose build selects files with its own filter
    /// compiles those, and a sibling of the same root compiles what the
    /// root's excludes leave.
    #[test]
    fn a_compilation_filter_picks_the_files_javac_compiles() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        touch(&p.join("src/module-info.java"));
        touch(&p.join("src/m/A.java"));
        let config = project(
            r#"{"version": 2, "modules": [{"id": ":root", "source_roots": [
                {"path": "src", "kind": "source", "language": "java",
                 "excludes": ["module-info.java"]}],
              "compilations": [
                {"name": "main", "source_roots": ["src"], "scopes": ["compile"]},
                {"name": "compile-java9", "source_roots": ["src"], "scopes": ["compile"],
                 "depends_on": ["main"],
                 "source_filter": {"includes": ["module-info.java"]}}]}]}"#,
        );
        let module = &config.modules[0];
        let names = |compilation: usize| -> Vec<String> {
            java_sources(module, &module.compilations[compilation], p)
                .iter()
                .map(|f| f.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        };
        assert_eq!(names(0), ["A.java"]);
        assert_eq!(names(1), ["module-info.java"]);
    }

    /// REQ-9949: a diagnostic goes to the one file whose full path it names,
    /// not to another file of its base name, and one naming no source of
    /// the run goes nowhere.
    #[test]
    fn javac_diagnostics_go_to_the_file_they_name() {
        let sources = [PathBuf::from("/p/x/A.java"), PathBuf::from("/p/y/A.java")];
        let found = JavacOutput::read(
            Some(1),
            "/p/y/A.java:3:5: compiler.err.cant.resolve.location: kindname.class, X, , , null\n\
             A.java:4:1: compiler.warn.raw.class.use: java.util.List, java.util.List<E>\n",
            &sources,
        );
        let files: Vec<(&str, u32)> = found
            .diagnostics
            .iter()
            .map(|d| (d.file.as_str(), d.line))
            .collect();
        assert_eq!(files, [("/p/y/A.java", 3)]);
        assert_eq!(
            found.elsewhere,
            [(Level::Warning, "compiler.warn.raw.class.use".to_string())]
        );
    }

    /// REQ-9949: `FullPathJavac` gives the full path of the file a
    /// diagnostic names, where `-XDrawDiagnostics` alone gives its base
    /// name. Runs only where the pinned JDK is installed.
    #[test]
    fn full_path_javac_names_full_paths() {
        let root = vlie_oracle::oracle::workspace_root().unwrap();
        let version = vlie_oracle::jdk::pinned_version(&root).unwrap();
        let Some(home) = vlie_oracle::jdk::installed_jdk(None, &version) else {
            assert!(std::env::var_os("CI").is_none(), "CI requires pinned javac");
            return;
        };
        let javac = vlie_oracle::jdk::javac(&home);
        let tmp = tempfile::TempDir::new().unwrap();
        let (x, y) = (tmp.path().join("x/A.java"), tmp.path().join("y/A.java"));
        fs::create_dir_all(x.parent().unwrap()).unwrap();
        fs::create_dir_all(y.parent().unwrap()).unwrap();
        fs::write(&x, "package x;\nclass A { java.util.List l; }\n").unwrap();
        fs::write(&y, "package y;\n\nclass A { int i = \"s\"; }\n").unwrap();
        let output = FullPathJavac::build(&javac, tmp.path().join("launcher"))
            .unwrap()
            .command()
            .args(["-XDrawDiagnostics", "-Xlint:all", "-d"])
            .arg(tmp.path().join("out"))
            .arg(&x)
            .arg(&y)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stderr).into_owned();
        let found = JavacOutput::read(output.status.code(), &text, &[x.clone(), y.clone()]);
        let lines: Vec<(PathBuf, u32, String)> = found
            .diagnostics
            .into_iter()
            .map(|d| (PathBuf::from(d.file), d.line, d.key))
            .collect();
        assert_eq!(
            lines,
            [
                (x, 2, "compiler.warn.raw.class.use".to_string()),
                (y, 3, "compiler.err.prob.found.req".to_string()),
            ]
        );
    }

    /// REQ-9791: a javac-only line whose keys are all setup keys counts as
    /// setup, another in the same file as its cascade, and the rest as
    /// Vlie's misses.
    #[test]
    fn setup_lines_are_counted_apart() {
        let key_map = KeyMap::from_descriptors();
        let javac = |file: &str, line, key: &str| {
            ToolDiagnostic::new(
                file.into(),
                line,
                1,
                key.into(),
                vlie_oracle::oracle::parse::Level::Error,
            )
        };
        let compiler = vec![
            javac("A.java", 1, "compiler.err.module.not.found"),
            javac(
                "A.java",
                2,
                "compiler.err.method.does.not.override.superclass",
            ),
            javac("B.java", 2, "compiler.err.prob.found.req"),
        ];
        let files = ["A.java".into(), "B.java".into()];
        let report = report::compare(&files, &compiler, &[], &key_map, BTreeMap::new());
        let split = split_setup(&report);
        assert_eq!(
            (
                split.setup_lines,
                split.setup_cascade_lines,
                split.javac_only_lines
            ),
            (1, 1, 1)
        );
        assert_eq!(
            split.setup_keys.get("compiler.err.module.not.found"),
            Some(&1)
        );
    }

    /// REQ-9789: a modular compilation's module path holds what its
    /// descriptor requires, comments and modifiers aside.
    #[test]
    fn a_descriptor_names_its_required_modules() {
        let text = "/* requires x; */ module m { // requires y;\n requires static a.b;\n requires transitive c; requires d ; exports m; }";
        assert_eq!(source_requires(text), ["a.b", "c", "d"]);
        assert_eq!(source_module_name(text).as_deref(), Some("m"));
        assert_eq!(
            source_module_name("open module a.b{}").as_deref(),
            Some("a.b")
        );
    }

    /// REQ-9789: a compilation runs after the ones it reads, within its
    /// module and across modules, whatever order the model lists them in.
    #[test]
    fn compilations_run_after_what_they_read() {
        let config = project(
            r#"{"version": 2, "modules": [
              {"id": ":b", "source_roots": [],
               "module_deps": [{"id": ":a", "scope": "test", "compilation": "testFixtures"}],
               "compilations": [
                 {"name": "test", "source_roots": [], "scopes": ["test"], "depends_on": ["main"]},
                 {"name": "main", "source_roots": [], "scopes": ["compile"]}]},
              {"id": ":a", "source_roots": [], "compilations": [
                 {"name": "testFixtures", "source_roots": [], "scopes": ["testFixtures"], "depends_on": ["main"]},
                 {"name": "main", "source_roots": [], "scopes": ["compile"]}]}]}"#,
        );
        let graph = Graph::new(&config, Path::new(""));
        let name = |node: Node| {
            let (module, compilation) = graph.compilation(node);
            format!("{}:{}", module.id, compilation.name)
        };
        let order: Vec<String> = graph.order().into_iter().map(name).collect();
        let at = |n: &str| order.iter().position(|o| o == n).unwrap();
        assert!(at(":b:main") < at(":b:test"));
        assert!(at(":a:main") < at(":a:testFixtures"));
        assert!(at(":a:testFixtures") < at(":b:test"));
        let b_test = graph
            .order()
            .into_iter()
            .find(|&n| name(n) == ":b:test")
            .unwrap();
        let reads: BTreeSet<String> = graph.reads(b_test).into_iter().map(name).collect();
        assert_eq!(
            reads,
            BTreeSet::from([":b:main".into(), ":a:testFixtures".into(), ":a:main".into()])
        );
    }

    /// REQ-9789: a run takes the build's module-system and preview flags,
    /// `--add-reads` only where it compiles a module, and the build's
    /// `-Xlint` options, which only its run at javac's default lints passes
    /// (ADR-0670).
    #[test]
    fn a_run_takes_the_builds_module_flags() {
        let args: Vec<String> = [
            "-Xlint:-options",
            "-Werror",
            "--add-modules",
            "a.b,c",
            "--add-reads=m=a.b",
            "--enable-preview",
            "--module-version",
            "1",
        ]
        .iter()
        .map(|a| a.to_string())
        .collect();
        let modular = build_flags(&args, true, Path::new("/proj/app"));
        assert_eq!(
            modular,
            [
                "-Xlint:-options",
                "--add-modules",
                "a.b,c",
                "--add-reads=m=a.b",
                "--enable-preview",
                "-Xdiags:compact"
            ]
        );
        assert_eq!(
            build_flags(&args, false, Path::new("/proj/app")),
            [
                "-Xlint:-options",
                "--add-modules",
                "a.b,c",
                "--enable-preview",
                "-Xdiags:compact"
            ]
        );
        assert_eq!(added_modules(&modular), ["a.b", "c"]);
        // A build's patch of a system module reaches a class-path run, with
        // relative paths resolved against the module directory in both spellings.
        let patched: Vec<String> = [
            "--patch-module",
            "java.base=libs/stub.jar",
            "--patch-module=java.sql=/b/sql.jar",
            "--patch-module=m=rel/a.jar",
            "-Werror",
        ]
        .iter()
        .map(|a| a.to_string())
        .collect();
        assert_eq!(
            build_flags(&patched, false, Path::new("/proj/app")),
            [
                "--patch-module",
                &format!(
                    "java.base={}",
                    Path::new("/proj/app/libs/stub.jar").display()
                ),
                &format!(
                    "--patch-module=java.sql={}",
                    Path::new("/b/sql.jar").display()
                ),
                &format!(
                    "--patch-module=m={}",
                    Path::new("/proj/app/rel/a.jar").display()
                ),
                "-Xdiags:compact"
            ]
        );
        // A modular test compilation patches its own main classes in. The
        // generated patch replaces both spellings of that module's build
        // patch while retaining the other module's argument verbatim.
        let dir = tempfile::tempdir().unwrap();
        let classes = dir.path().join("classes");
        fs::create_dir(&classes).unwrap();
        fs::write(
            classes.join("module-info.class"),
            include_bytes!(
                "../../../vlie-binary-library-tests/tests/fixtures/modules/api/module-info.class"
            ),
        )
        .unwrap();
        let descriptor = dir.path().join("module-info.java");
        fs::write(&descriptor, "module api {}\n").unwrap();
        let run = Run {
            name: ":api:test".into(),
            sources: vec![descriptor],
            path: vec![classes.clone()],
            module_path: Vec::new(),
            lombok: None,
            modular: true,
            out: dir.path().join("out"),
            level: None,
            requested_level: None,
            flags: [
                "--patch-module",
                "api=/build/classes",
                "--patch-module=java.base=/b/stub.jar",
                "--patch-module=api=/x",
            ]
            .map(str::to_owned)
            .to_vec(),
            module: ":api".into(),
            jdk: None,
            werror: false,
        };
        let args = javac_args(
            &run,
            Setting::Default,
            &Platform::Own,
            &dir.path().join("args"),
        );
        let patches: Vec<_> = args
            .iter()
            .enumerate()
            .filter(|(_, arg)| arg.starts_with("--patch-module"))
            .collect();
        assert_eq!(patches.len(), 2);
        assert_eq!(patches[0].1, "--patch-module=java.base=/b/stub.jar");
        assert_eq!(patches[1].1, "--patch-module");
        assert_eq!(args[patches[1].0 + 1], format!("api={}", classes.display()));
        assert!(
            !args
                .iter()
                .any(|arg| arg == "api=/build/classes" || arg == "--patch-module=api=/x")
        );
    }

    /// A JDK home whose `release` file says `version`.
    fn fake_jdk(dir: &Path, version: &str) -> PathBuf {
        let home = dir.join(format!("jdk-{version}"));
        fs::create_dir_all(home.join("bin")).unwrap();
        fs::write(
            home.join("release"),
            format!("IMPLEMENTOR=\"x\"\nJAVA_VERSION=\"{version}\"\n"),
        )
        .unwrap();
        home
    }

    /// REQ-7063: a compilation whose toolchain is another JDK compiles with
    /// the reference javac against that JDK's classes, unless it uses
    /// preview features at an older release, which only its own javac
    /// accepts; a `--release` compilation keeps the reference platform.
    #[test]
    fn a_toolchain_jdk_is_the_runs_platform() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        let reference = fake_jdk(p, "25.0.5");
        let jdk21 = fake_jdk(p, "21.0.13");
        touch(&p.join("a/src/main/java/a/A.java"));
        let model = |args: &str, level: &str| {
            project(&format!(
                r#"{{"version": 2, "modules": [{{"id": ":a",
                  "source_roots": [{{"path": "a/src/main/java", "kind": "source", "language": "java"}}],
                  "compilations": [{{"name": "main", "source_roots": ["a/src/main/java"], "scopes": ["compile"],
                    {level}, "java_compiler_args": [{args}], "java_home": "{home}"}}]}}]}}"#,
                home = jdk21.display()
            ))
        };
        let platform = |config: &ProjectConfig| {
            let runs = plan(config, p, &p.join("classes"), JAVAC_25);
            runs[0].platform(&reference, JAVAC_25)
        };
        let source = model(r#""-Werror""#, r#""java_source": 21"#);
        assert_eq!(platform(&source), Platform::System(jdk21.clone()));
        let runs = plan(&source, p, &p.join("classes"), JAVAC_25);
        assert!(runs[0].werror);
        let args = javac_args(
            &runs[0],
            Setting::Default,
            &platform(&source),
            Path::new("f"),
        );
        assert!(
            args.windows(2)
                .any(|w| w[0] == "--system" && Path::new(&w[1]) == jdk21)
        );
        assert!(!args.contains(&"-Werror".to_string()));
        let release = model("", r#""java_release": 21"#);
        assert_eq!(platform(&release), Platform::Own);
        let target_8 = model("", r#""java_source": 8"#);
        assert_eq!(platform(&target_8), Platform::Own);
        let preview = model(r#""--enable-preview""#, r#""java_release": 21"#);
        assert_eq!(platform(&preview), Platform::Javac(jdk21.clone()));
    }

    /// REQ-7063: a compilation only its toolchain's javac compiles is read
    /// by its dependents as the build left its classes.
    #[test]
    fn a_preview_compilation_is_read_as_the_build_left_it() {
        // Where the model names the level: the compilation, or its module as
        // a target alone.
        for (of_compilation, of_module) in [
            (r#""java_release": 21,"#, ""),
            ("", r#""compiler": {"java_target": 21},"#),
        ] {
            reads_the_built_classes(of_compilation, of_module);
        }
    }

    fn reads_the_built_classes(of_compilation: &str, of_module: &str) {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        let jdk21 = fake_jdk(p, "21.0.13");
        touch(&p.join("native/src/main/java/n/N.java"));
        touch(&p.join("server/src/main/java/s/S.java"));
        fs::create_dir_all(p.join("native/build/classes/java/main")).unwrap();
        let config = project(&format!(
            r#"{{"version": 2, "modules": [
              {{"id": ":native", {of_module} "source_roots": [{{"path": "native/src/main/java", "kind": "source", "language": "java"}}],
                "compilations": [{{"name": "main", "source_roots": ["native/src/main/java"], "scopes": ["compile"],
                  {of_compilation} "java_compiler_args": ["--enable-preview"], "java_home": "{home}",
                  "java_output": "{out}"}}]}},
              {{"id": ":server", "source_roots": [{{"path": "server/src/main/java", "kind": "source", "language": "java"}}],
                "module_deps": [{{"id": ":native", "scope": "compile"}}],
                "compilations": [{{"name": "main", "source_roots": ["server/src/main/java"], "scopes": ["compile"],
                  "java_release": 25}}]}}]}}"#,
            home = jdk21.display(),
            out = p.join("native/build/classes/java/main").display(),
        ));
        let runs = plan(&config, p, &p.join("classes"), JAVAC_25);
        assert_eq!(runs[1].name, ":server:main");
        assert_eq!(runs[1].path, [p.join("native/build/classes/java/main")]);
    }

    /// REQ-7064, REQ-7065: a run reads the classes another compiler wrote
    /// for its own compilation and for each it reads, and an ordered
    /// classpath puts each entry where the build does.
    #[test]
    fn a_run_follows_the_builds_classpath_order() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        touch(&p.join("lib/src/main/java/l/L.java"));
        touch(&p.join("app/src/test/java/a/ATest.java"));
        touch(&p.join("repo/shaded.jar"));
        fs::create_dir_all(p.join("lib/target/kotlin")).unwrap();
        let config = project(&format!(
            r#"{{"version": 2,
              "jar_pool": [{{"id": "s", "group": "g", "artifact": "s", "version": "1", "path": "{jar}"}}],
              "modules": [
                {{"id": ":lib", "source_roots": [{{"path": "lib/src/main/java", "kind": "source", "language": "java"}}],
                  "compilations": [{{"name": "main", "source_roots": ["lib/src/main/java"], "scopes": ["compile"],
                    "other_outputs": [{{"compiler": "kotlinc", "path": "{kotlin}"}}]}}]}},
                {{"id": ":app", "source_roots": [{{"path": "app/src/test/java", "kind": "test", "language": "java"}}],
                  "compilations": [{{"name": "test", "source_roots": ["app/src/test/java"], "scopes": ["test"],
                    "classpath": [{{"module": ":lib", "compilation": "main"}}, {{"ref": 0}}]}}]}}]}}"#,
            jar = p.join("repo/shaded.jar").display(),
            kotlin = p.join("lib/target/kotlin").display(),
        ));
        let classes = p.join("classes");
        let runs = plan(&config, p, &classes, JAVAC_25);
        let names: Vec<&str> = runs.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, [":lib:main", ":app:test"]);
        assert_eq!(runs[0].path, [p.join("lib/target/kotlin")]);
        assert_eq!(
            runs[1].path,
            [
                classes.join("lib/main"),
                p.join("lib/target/kotlin"),
                p.join("repo/shaded.jar")
            ]
        );
    }

    /// REQ-9789: a run takes the module path the build passes, with a
    /// compilation's class directory read as the classes its run writes,
    /// after that run, and the entries leave the class path.
    #[test]
    fn a_run_takes_the_builds_module_path() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        touch(&p.join("app/src/main/java/a/A.java"));
        touch(&p.join("server/src/main/java/s/S.java"));
        touch(&p.join("repo/lucene.jar"));
        let module_path = std::env::join_paths([
            p.join("server/build/classes"),
            p.join("repo/lucene.jar"),
            p.join("repo/missing.jar"),
        ])
        .unwrap();
        let config = project(&format!(
            r#"{{"version": 2,
              "jar_pool": [{{"id": "l", "group": "g", "artifact": "l", "version": "1", "path": "{jar}"}}],
              "modules": [
                {{"id": ":app", "source_roots": [{{"path": "app/src/main/java", "kind": "source", "language": "java"}}],
                  "compilations": [{{"name": "main", "source_roots": ["app/src/main/java"], "scopes": ["compile"],
                    "java_compiler_args": ["--add-modules=ALL-MODULE-PATH", "--module-path={mp}"],
                    "classpath": [{{"ref": 0}}]}}]}},
                {{"id": ":server", "source_roots": [{{"path": "server/src/main/java", "kind": "source", "language": "java"}}],
                  "compilations": [{{"name": "main", "source_roots": ["server/src/main/java"], "scopes": ["compile"],
                    "java_output": "{out}"}}]}}]}}"#,
            jar = p.join("repo/lucene.jar").display(),
            mp = module_path.to_string_lossy(),
            out = p.join("server/build/classes").display(),
        ));
        let classes = p.join("classes");
        let runs = plan(&config, p, &classes, JAVAC_25);
        let names: Vec<&str> = runs.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, [":server:main", ":app:main"]);
        assert_eq!(
            runs[1].module_path,
            [classes.join("server/main"), p.join("repo/lucene.jar")]
        );
        assert!(runs[1].path.is_empty());
    }

    /// REQ-9789: a relative `--module-path` entry containing `..` that names
    /// a sibling compilation's output directory establishes the build edge
    /// and maps to that run's own output directory.
    #[test]
    fn a_relative_module_path_with_parent_dir_maps_to_the_runs_output() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        touch(&p.join("app/src/main/java/a/A.java"));
        touch(&p.join("server/src/main/java/s/S.java"));
        fs::create_dir_all(p.join("server/build/classes")).unwrap();
        let config = project(&format!(
            r#"{{"version": 2, "modules": [
              {{"id": ":app", "path": "app",
                "source_roots": [{{"path": "app/src/main/java", "kind": "source", "language": "java"}}],
                "compilations": [{{"name": "main", "source_roots": ["app/src/main/java"], "scopes": ["compile"],
                  "java_compiler_args": ["--module-path=../server/build/classes"]}}]}},
              {{"id": ":server", "path": "server",
                "source_roots": [{{"path": "server/src/main/java", "kind": "source", "language": "java"}}],
                "compilations": [{{"name": "main", "source_roots": ["server/src/main/java"], "scopes": ["compile"],
                  "java_output": "{out}"}}]}}]}}"#,
            out = p.join("server/build/classes").display(),
        ));
        let classes = p.join("classes");
        let runs = plan(&config, p, &classes, JAVAC_25);
        let names: Vec<&str> = runs.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, [":server:main", ":app:main"]);
        assert_eq!(runs[1].module_path, [classes.join("server/main")]);
    }

    /// REQ-7069: a run whose build's processor path holds Lombok runs
    /// Lombok's processors alone from that path, with processing on; one
    /// whose processor path holds other processors runs none.
    #[test]
    fn a_run_runs_the_builds_lombok() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        let lombok = p.join("lombok-dir");
        let other = p.join("other-dir");
        for (entry, providers) in [
            (
                &lombok,
                format!(
                    "{LOMBOK_PROCESSOR}\nlombok.launch.AnnotationProcessorHider$ClaimingProcessor\n"
                ),
            ),
            (&other, "com.example.Gen\n".to_string()),
        ] {
            fs::create_dir_all(entry.join("META-INF/services")).unwrap();
            fs::write(
                entry.join("META-INF/services").join(PROCESSOR_SERVICE),
                providers,
            )
            .unwrap();
        }
        let joined = |entries: &[&PathBuf]| {
            std::env::join_paths(entries)
                .unwrap()
                .to_string_lossy()
                .into_owned()
        };
        let lombok_of = |args: &[String]| lombok_of(&vlie_salsa::JavacOptions::parse(args));
        let found = lombok_of(&["-processorpath".into(), joined(&[&other, &lombok])]).unwrap();
        assert_eq!(found.path, [other.clone(), lombok]);
        assert_eq!(
            found.processors,
            [
                LOMBOK_PROCESSOR,
                "lombok.launch.AnnotationProcessorHider$ClaimingProcessor"
            ]
        );
        assert_eq!(
            lombok_of(&["-processorpath".into(), joined(&[&other])]),
            None
        );
        assert_eq!(lombok_of(&[]), None);

        let run = Run {
            name: ":a:test".into(),
            sources: Vec::new(),
            path: Vec::new(),
            module_path: Vec::new(),
            lombok: Some(found),
            modular: false,
            out: p.join("out"),
            level: None,
            requested_level: None,
            flags: Vec::new(),
            module: ":a".into(),
            jdk: None,
            werror: false,
        };
        let args = javac_args(&run, Setting::Default, &Platform::Own, &p.join("args"));
        assert!(!args.iter().any(|a| a == "-proc:none"));
        let at = args.iter().position(|a| a == "-processor").unwrap();
        assert_eq!(
            args[at + 1],
            format!("{LOMBOK_PROCESSOR},lombok.launch.AnnotationProcessorHider$ClaimingProcessor")
        );
        assert!(args.iter().any(|a| a == "-proc:full"));
        assert!(uses_lombok("import lombok.Builder;"));
        assert!(!uses_lombok("class A {}"));
    }

    /// REQ-7069: a relative `-processorpath` entry resolves against the
    /// module directory so Lombok is found and javac receives the resolved
    /// path, while an absolute entry stays as written.
    #[test]
    fn a_relative_processor_path_resolves_against_the_module_directory() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        touch(&p.join("app/src/main/java/a/A.java"));
        let lombok = p.join("app/lib/lombok");
        let other = p.join("shared/other");
        for (entry, providers) in [
            (
                &lombok,
                format!(
                    "{LOMBOK_PROCESSOR}\nlombok.launch.AnnotationProcessorHider$ClaimingProcessor\n"
                ),
            ),
            (&other, "com.example.Gen\n".to_string()),
        ] {
            fs::create_dir_all(entry.join("META-INF/services")).unwrap();
            fs::write(
                entry.join("META-INF/services").join(PROCESSOR_SERVICE),
                providers,
            )
            .unwrap();
        }
        let processor_path = std::env::join_paths([other.as_path(), Path::new("lib/lombok")])
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let config = project(&format!(
            r#"{{"version": 2, "modules": [{{"id": ":app", "path": "app",
              "source_roots": [{{"path": "app/src/main/java", "kind": "source", "language": "java"}}],
              "compilations": [{{"name": "main", "source_roots": ["app/src/main/java"], "scopes": ["compile"],
                "java_compiler_args": ["-processorpath", "{pp}"]}}]}}]}}"#,
            pp = processor_path,
        ));
        let runs = plan(&config, p, &p.join("classes"), JAVAC_25);
        assert_eq!(runs.len(), 1);
        let found = runs[0]
            .lombok
            .as_ref()
            .expect("relative -processorpath entry under module dir should find Lombok");
        assert_eq!(found.path, [other.clone(), lombok.clone()]);
        assert_eq!(
            found.processors,
            [
                LOMBOK_PROCESSOR,
                "lombok.launch.AnnotationProcessorHider$ClaimingProcessor"
            ]
        );
        let args = javac_args(&runs[0], Setting::Default, &Platform::Own, &p.join("args"));
        let at = args
            .iter()
            .position(|a| a == "-processorpath")
            .expect("javac args should pass -processorpath");
        let expected_pp = std::env::join_paths([&other, &lombok])
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert_eq!(args[at + 1], expected_pp);
    }

    /// REQ-7069, REQ-9789: a root module without a `path` field resolves
    /// relative `--processor-path` and `--module-path` entries from
    /// module-level compiler arguments against the project root.
    #[test]
    fn a_root_module_resolves_relative_processor_and_module_paths() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        touch(&p.join("src/main/java/a/A.java"));
        let lombok = p.join("lib/lombok");
        fs::create_dir_all(lombok.join("META-INF/services")).unwrap();
        fs::write(
            lombok.join("META-INF/services").join(PROCESSOR_SERVICE),
            format!("{LOMBOK_PROCESSOR}\n"),
        )
        .unwrap();
        let dep_jar = p.join("mods/dep.jar");
        touch(&dep_jar);
        let config = project(
            r#"{"version": 2, "modules": [{"id": ":root",
              "source_roots": [{"path": "src/main/java", "kind": "source", "language": "java"}],
              "compiler": {"java_compiler_args": ["--processor-path=lib/lombok", "--module-path=mods/dep.jar"]}}]}"#,
        );
        let runs = plan(&config, p, &p.join("classes"), JAVAC_25);
        assert_eq!(runs.len(), 1);
        let found = runs[0]
            .lombok
            .as_ref()
            .expect("root module relative --processor-path should find Lombok");
        assert_eq!(found.path, [lombok]);
        assert_eq!(found.processors, [LOMBOK_PROCESSOR]);
        assert_eq!(runs[0].module_path, [dep_jar]);
    }

    /// REQ-7066: a diagnostic javac prints with no file is a line of the
    /// run's module at line 0, and a run of a `-Werror` build that ends with
    /// a warning and no error gets javac's `warnings.and.werror` there.
    #[test]
    fn position_less_diagnostics_are_module_lines() {
        let run = |werror| Run {
            name: ":a:main".into(),
            sources: Vec::new(),
            path: Vec::new(),
            module_path: Vec::new(),
            lombok: None,
            modular: false,
            out: PathBuf::new(),
            level: None,
            requested_level: None,
            flags: Vec::new(),
            module: ":a".into(),
            jdk: None,
            werror,
        };
        let output = |text: &str| JavacOutput {
            failure: None,
            ..JavacOutput::read(Some(0), text, &["A.java".into()])
        };
        let warned = output(
            "- compiler.warn.source.no.bootclasspath: 8\nA.java:1:1: compiler.warn.raw.class.use: x\n",
        );
        let keys = |lines: Vec<ToolDiagnostic>| -> Vec<(String, u32, String)> {
            lines.into_iter().map(|d| (d.file, d.line, d.key)).collect()
        };
        assert_eq!(
            keys(position_less(&run(true), &warned)),
            [
                (
                    "<module :a>".into(),
                    0,
                    "compiler.warn.source.no.bootclasspath".into()
                ),
                (
                    "<module :a>".into(),
                    0,
                    "compiler.err.warnings.and.werror".into()
                ),
            ]
        );
        assert_eq!(position_less(&run(false), &warned).len(), 1);
        let failed = output("A.java:1:1: compiler.err.x\nA.java:2:1: compiler.warn.y\n");
        assert!(position_less(&run(true), &failed).is_empty());
    }

    /// REQ-7066: a compilation-level diagnostic `vlie check` prints against
    /// a module's build file belongs to that module.
    #[test]
    fn a_descriptor_names_its_module() {
        let config = project(
            r#"{"version": 2, "build_system": "maven", "modules": [
              {"id": ":root", "path": "", "source_roots": []},
              {"id": ":core", "path": "core", "source_roots": []}]}"#,
        );
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        touch(&p.join("pom.xml"));
        touch(&p.join("core/pom.xml"));
        let at = |rel: &str| p.join(rel).display().to_string();
        assert_eq!(
            descriptor_module(&config, p, &at("core/pom.xml")).as_deref(),
            Some(":core")
        );
        assert_eq!(
            descriptor_module(&config, p, &at("pom.xml")).as_deref(),
            Some(":root")
        );
        assert_eq!(descriptor_module(&config, p, &at("core/A.java")), None);
    }

    /// The oracle's javac run gives method resolution errors in the form the
    /// build's javac gives them: compact unless the build passes
    /// `-Xdiags:verbose` or `-XDrawDiagnostics`, a later `-Xdiags:` winning.
    #[test]
    fn a_run_takes_the_builds_diagnostics_form() {
        let form = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            vlie_oracle::oracle::diagnostics_form(&args)
        };
        assert_eq!(form(&[]), "-Xdiags:compact");
        assert_eq!(form(&["-Xdiags:verbose"]), "-Xdiags:verbose");
        assert_eq!(form(&["-XDrawDiagnostics"]), "-Xdiags:verbose");
        assert_eq!(
            form(&["-XDrawDiagnostics", "-Xdiags:compact"]),
            "-Xdiags:compact"
        );
        assert_eq!(
            form(&["-Xdiags:verbose", "-Xdiags:compact"]),
            "-Xdiags:compact"
        );
    }
}
