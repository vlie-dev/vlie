// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public benchmark harness component contracts.

use vlie_test_support as _;

mod facts_cache {
    use vlie_bench_harness::facts::cache::{java_sources, key};
    use vlie_sync_dispatch::ProjectConfig;

    fn project() -> (tempfile::TempDir, ProjectConfig) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src/p")).unwrap();
        std::fs::write(dir.path().join("src/p/A.java"), "class A {}").unwrap();
        std::fs::write(dir.path().join("src/module-info.java"), "module m {}").unwrap();
        std::fs::write(dir.path().join("Oracle.java"), "class Oracle {}").unwrap();
        let config: ProjectConfig = serde_json::from_str(
            r#"{"version": 2, "modules": [{"id": ":app", "source_roots": [
                {"path": "src", "kind": "source", "language": "java"}]}]}"#,
        )
        .unwrap();
        (dir, config)
    }

    #[test]
    fn the_key_changes_when_a_source_byte_changes() {
        let (dir, config) = project();
        let oracle = dir.path().join("Oracle.java");
        let before = key(dir.path(), &config, "25", &oracle).unwrap();
        assert_eq!(key(dir.path(), &config, "25", &oracle).unwrap(), before);
        std::fs::write(dir.path().join("src/p/A.java"), "class B {}").unwrap();
        assert_ne!(key(dir.path(), &config, "25", &oracle).unwrap(), before);
    }

    #[test]
    fn the_key_changes_with_the_jdk_and_the_classpath() {
        let (dir, mut config) = project();
        let oracle = dir.path().join("Oracle.java");
        let before = key(dir.path(), &config, "25", &oracle).unwrap();
        assert_ne!(key(dir.path(), &config, "21", &oracle).unwrap(), before);
        config.modules[0].dependencies = vec![
            serde_json::from_str(
                r#"{"id": "g:a:1", "group": "g", "artifact": "a", "version": "1",
                    "path": "/a.jar"}"#,
            )
            .unwrap(),
        ];
        assert_ne!(key(dir.path(), &config, "25", &oracle).unwrap(), before);
    }

    /// javac compiles for the release the model states, so facts derived for
    /// another one don't stand.
    #[test]
    fn the_key_changes_with_the_release_a_module_compiles_for() {
        let (dir, mut config) = project();
        let oracle = dir.path().join("Oracle.java");
        let before = key(dir.path(), &config, "25", &oracle).unwrap();
        config.modules[0].compiler =
            Some(serde_json::from_value(serde_json::json!({"java_release": 17})).unwrap());
        assert_ne!(key(dir.path(), &config, "25", &oracle).unwrap(), before);
    }

    /// An archive javac couldn't read, and one rebuilt at the same path,
    /// change what each name on the classpath resolves to.
    #[test]
    fn the_key_changes_when_an_archive_appears_or_its_bytes_change() {
        let (dir, mut config) = project();
        let oracle = dir.path().join("Oracle.java");
        let jar = dir.path().join("a.jar");
        config.modules[0].dependencies = vec![
            serde_json::from_value(serde_json::json!({"id": "g:a:1", "group": "g",
                "artifact": "a", "version": "1", "path": jar}))
            .unwrap(),
        ];
        let absent = key(dir.path(), &config, "25", &oracle).unwrap();
        std::fs::write(&jar, "one").unwrap();
        let first = key(dir.path(), &config, "25", &oracle).unwrap();
        assert_ne!(first, absent);
        std::fs::write(&jar, "two").unwrap();
        assert_ne!(key(dir.path(), &config, "25", &oracle).unwrap(), first);
    }

    /// A class directory on the classpath is read as an archive is.
    #[test]
    fn the_key_changes_when_a_class_directory_changes() {
        let (dir, mut config) = project();
        let oracle = dir.path().join("Oracle.java");
        let classes = dir.path().join("classes");
        std::fs::create_dir(&classes).unwrap();
        config.modules[0].dependencies = vec![
            serde_json::from_value(serde_json::json!({"id": "g:a:1", "group": "g",
                "artifact": "a", "version": "1", "path": classes}))
            .unwrap(),
        ];
        let before = key(dir.path(), &config, "25", &oracle).unwrap();
        std::fs::write(classes.join("A.class"), "a").unwrap();
        assert_ne!(key(dir.path(), &config, "25", &oracle).unwrap(), before);
    }

    /// A source tree that can't be read isn't one without files.
    #[test]
    fn an_unreadable_source_root_fails_and_an_absent_one_is_empty() {
        let (dir, mut config) = project();
        let oracle = dir.path().join("Oracle.java");
        config.modules[0].source_roots[0].path = "absent".into();
        assert!(key(dir.path(), &config, "25", &oracle).is_ok());
        // Windows reports a path through a file as one that doesn't exist.
        #[cfg(unix)]
        {
            config.modules[0].source_roots[0].path = "src/p/A.java/nested".into();
            let error = key(dir.path(), &config, "25", &oracle).unwrap_err();
            assert!(format!("{error:#}").contains("nested"), "{error:#}");
        }
    }

    #[test]
    fn module_info_is_not_a_source_the_oracle_compiles() {
        let (dir, config) = project();
        let files = java_sources(dir.path(), &config).unwrap();
        assert_eq!(files.len(), 1);
        assert!(files.iter().all(|f| f.ends_with("src/p/A.java")));
    }
}

mod facts_file {
    use std::path::Path;
    #[cfg(unix)]
    use std::path::PathBuf;
    use vlie_bench_harness::facts::Facts;
    #[cfg(unix)]
    use vlie_bench_harness::facts::derive_with;
    use vlie_bench_harness::facts::schema::{Pos, Span};

    /// One fact of every kind, as the oracle writes them.
    const SAMPLE: &str = include_str!("fixtures/facts-sample.jsonl");

    #[test]
    fn a_facts_file_round_trips_through_its_json_lines() {
        let root = Path::new("/project");
        let facts = Facts::parse(root, SAMPLE).unwrap();
        assert_eq!(facts.files().len(), 1);
        assert_eq!(facts.decls()[0].name_range, Span(2, 13, 2, 14));
        assert_eq!(
            facts.refs()[0].class_name.as_deref(),
            Some("java.lang.String")
        );
        assert_eq!(facts.selects()[0].pos, Pos(5, 10));
        assert_eq!(facts.calls()[0].paren, Some(Pos(5, 17)));
        assert_eq!(facts.summary().counts.get("compilations"), Some(&1));
        assert_eq!(facts.summary().unresolved, 1);
        assert_eq!(facts.root(), root);
        let again = Facts::parse(root, &facts.to_jsonl().unwrap()).unwrap();
        assert_eq!(again, facts);
    }

    /// The JDK whose `java` copies the project's `oracle-output.jsonl` in
    /// place of running the oracle, and adds a line to its `oracle-runs`. It's
    /// a shell script, so the tests that use it run on Unix.
    #[cfg(unix)]
    fn stub_jdk() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/stub-jdk")
    }

    /// A synced project without sources, whose stub oracle writes `output`.
    #[cfg(unix)]
    fn stub_project(output: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".vlie")).unwrap();
        std::fs::write(
            dir.path().join(".vlie/project.json"),
            r#"{"version": 2, "modules": []}"#,
        )
        .unwrap();
        std::fs::write(dir.path().join("oracle-output.jsonl"), output).unwrap();
        dir
    }

    /// How often the stub oracle ran for `project`.
    #[cfg(unix)]
    fn runs(project: &Path) -> usize {
        std::fs::read_to_string(project.join("oracle-runs")).map_or(0, |text| text.lines().count())
    }

    #[cfg(unix)]
    const ONE_FILE: &str = r#"{"k":"file","file":"A.java","module":":app","compilation":"main","lines":1,"chars":10}
    {"k":"summary","project":"p","jdk":"25","files":1,"compilations":1,"file":1,"errors":0,"unresolved":0,"max_unresolved":0}
    "#;

    #[cfg(unix)]
    #[test]
    fn cached_facts_are_read_again_and_damaged_ones_are_derived_again() {
        let project = stub_project(ONE_FILE);
        let cache = tempfile::tempdir().unwrap();
        let derive = || {
            derive_with(
                &vlie_core::OsProcessRunner,
                project.path(),
                &stub_jdk(),
                0,
                cache.path(),
            )
        };
        let first = derive().unwrap();
        assert_eq!(derive().unwrap(), first);
        assert_eq!(runs(project.path()), 1);
        let file = std::fs::read_dir(cache.path())
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let summary = ONE_FILE.lines().last().unwrap();
        for damaged in ["{\"k\":\"fi", "", summary] {
            std::fs::write(&file, damaged).unwrap();
            assert_eq!(derive().unwrap(), first, "{damaged:?}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), ONE_FILE);
        }
        assert_eq!(runs(project.path()), 4);
    }

    /// With no compiled file every category has no site, and a comparison
    /// would report nothing wrong.
    #[cfg(unix)]
    #[test]
    fn a_project_javac_compiles_no_file_of_is_rejected() {
        let project = stub_project(
            r#"{"k":"summary","project":"p","jdk":"25","files":0,"compilations":1,"errors":0,"unresolved":0,"max_unresolved":0}"#,
        );
        let cache = tempfile::tempdir().unwrap();
        let error = derive_with(
            &vlie_core::OsProcessRunner,
            project.path(),
            &stub_jdk(),
            0,
            cache.path(),
        )
        .unwrap_err();
        assert!(error.to_string().contains("no Java source"), "{error}");
    }

    /// A file whose scan stopped leaves its later facts out, so its answers
    /// would be judged against a part of them.
    #[cfg(unix)]
    #[test]
    fn facts_with_a_stopped_scan_are_rejected() {
        let output = ONE_FILE.replace(r#""file":1"#, r#""file":1,"scan_failures":1"#);
        let project = stub_project(&output);
        let cache = tempfile::tempdir().unwrap();
        let error = derive_with(
            &vlie_core::OsProcessRunner,
            project.path(),
            &stub_jdk(),
            0,
            cache.path(),
        )
        .unwrap_err();
        assert!(error.to_string().contains("the scan of 1 file"), "{error}");
    }

    #[test]
    fn a_path_converts_between_absolute_and_relative() {
        let facts = Facts::parse(Path::new("/project"), SAMPLE).unwrap();
        let absolute = facts.absolute("src/A.java");
        assert_eq!(absolute, Path::new("/project/src/A.java"));
        assert_eq!(facts.relative(&absolute), "src/A.java");
    }
}

mod fact_tokens {
    use vlie_bench_harness::facts::check::{bare, type_tokens};

    #[test]
    fn a_qualified_type_prints_by_its_simple_names() {
        assert_eq!(
            type_tokens("java.util.Map<java.lang.String, a.B$C>[]"),
            ["Map", "<", "String", ",", "B$C", ">", "[", "]"]
        );
        assert_eq!(bare("get(int index) : E"), "get");
    }
}

mod facts_oracle {
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::OnceLock;

    use vlie_bench_harness::facts::documents::{Fold, VarHint};
    use vlie_bench_harness::facts::positions::{Category, Expected, Location, Site};
    use vlie_bench_harness::facts::schema::{Pos, Span};
    use vlie_bench_harness::facts::{Facts, derive_with};

    fn fixture() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/facts-project")
    }

    /// The home of a JDK 21 or newer: `JAVA_HOME`, else the one `java` on `PATH`
    /// reports as `java.home`.
    fn jdk_home() -> Option<PathBuf> {
        let candidates = std::env::var_os("JAVA_HOME")
            .map(PathBuf::from)
            .into_iter()
            .chain(path_java_home());
        candidates.into_iter().find(|home| {
            let Ok(out) = Command::new(home.join("bin/java")).arg("-version").output() else {
                return false;
            };
            let text = String::from_utf8_lossy(&out.stderr);
            let major = text
                .split('"')
                .nth(1)
                .and_then(|v| v.split('.').next())
                .and_then(|v| v.parse::<u32>().ok());
            major.is_some_and(|m| m >= 21)
        })
    }

    fn path_java_home() -> Option<PathBuf> {
        let out = Command::new("java")
            .args(["-XshowSettings:properties", "-version"])
            .output()
            .ok()?;
        String::from_utf8_lossy(&out.stderr)
            .lines()
            .find_map(|l| l.trim().strip_prefix("java.home = ").map(PathBuf::from))
    }

    /// The fixture's facts, derived into a cache the test processes share, so a
    /// run after the first reads them instead of compiling again. The oracle
    /// renames a finished file into place, so concurrent derives can't tear it.
    fn facts() -> Option<&'static Facts> {
        static FACTS: OnceLock<Option<Facts>> = OnceLock::new();
        FACTS
            .get_or_init(|| {
                let Some(home) = jdk_home() else {
                    vlie_test_support::lacks("a JDK 21 or newer in JAVA_HOME or on PATH", false);
                    return None;
                };
                let cache = std::env::temp_dir().join("vlie-bench-facts-tests");
                Some(
                    derive_with(&vlie_core::OsProcessRunner, &fixture(), &home, 0, &cache).unwrap(),
                )
            })
            .as_ref()
    }

    fn file(name: &str) -> PathBuf {
        fixture().join("src/main/java/shapes").join(name)
    }

    #[test]
    fn the_oracle_lists_every_declared_type_and_method() {
        let Some(facts) = facts() else { return };
        assert_eq!(facts.summary().files, 5);
        assert_eq!(facts.summary().unresolved, 0);
        assert_eq!(facts.summary().errors, 0);
        let declared = facts
            .decls()
            .iter()
            .filter(|d| ["class", "interface", "method", "constructor"].contains(&d.kind.as_str()))
            .count();
        // Five named types, twelve methods (one in an anonymous class) and two
        // constructors; the default constructors are javac's and have no
        // declaration.
        assert_eq!(declared, 19);
        // The five and the annotation type `Test`.
        assert_eq!(facts.decls().iter().filter(|d| d.top).count(), 6);
    }

    fn test_file(name: &str) -> PathBuf {
        fixture().join("src/test/java").join(name)
    }

    #[test]
    fn every_multi_line_body_and_block_must_be_folded() {
        let Some(facts) = facts() else { return };
        let folds = facts.folds(&test_file("shapes/AppTest.java"));
        let lines: Vec<(u32, u32)> = folds.iter().map(|f| (f.first, f.last)).collect();
        // The class; `emptyArea` from its annotation to its `{`; its `if` block;
        // `eachArea`; its `for` block; `shapes`; the anonymous class from its
        // `new`; and `run` from its annotation.
        assert_eq!(
            lines,
            vec![
                (5, 5),
                (7, 8),
                (17, 17),
                (22, 23),
                (24, 24),
                (29, 29),
                (30, 30),
                (31, 32)
            ]
        );
        let shape = facts.folds(&file("Shape.java"));
        assert_eq!(shape.len(), 1, "{shape:?}");
        assert_static_initializer(&jdk_home().expect("the fixture had a JDK"));
    }

    /// The JDK locates a static initializer at its modifier. Its actual
    /// brace starts the fold, and its local class is not in the outline.
    fn assert_static_initializer(home: &Path) {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("demo");
        std::fs::create_dir_all(project.join(".vlie")).unwrap();
        std::fs::create_dir_all(project.join("src")).unwrap();
        std::fs::write(
            project.join(".vlie/project.json"),
            r#"{"version": 2, "modules": [{"id": ":", "source_roots": [
                {"path": "src", "kind": "source", "language": "java"}]}]}"#,
        )
        .unwrap();
        let source = "class A {\n    static\n    {\n        class Local {}\n\n    }\n}\n";
        std::fs::write(project.join("src/A.java"), source).unwrap();

        let facts = derive_with(
            &vlie_core::OsProcessRunner,
            &project,
            home,
            0,
            &dir.path().join("cache"),
        )
        .unwrap();

        let folds = facts.folds(&project.join("src/A.java"));
        assert!(folds.contains(&Fold { first: 1, last: 2 }), "{folds:?}");
        let outline = facts.positions(Category::SourceFile, 1);
        assert_eq!(outline[0].expected, Expected::Symbols(vec!["A".into()]));
    }

    #[test]
    fn a_comment_lists_its_links_and_a_plain_word_inside_it() {
        let Some(facts) = facts() else { return };
        assert_eq!(facts.comments().len(), 7);
        let links = facts.link_files(10);
        let found: Vec<(PathBuf, Vec<String>)> =
            links.into_iter().map(|l| (l.file, l.expected)).collect();
        // The string literal's and the text block's URLs are not in comments.
        assert_eq!(
            found,
            vec![
                (
                    test_file("org/junit/jupiter/api/Test.java"),
                    vec!["https://junit.org/junit5/docs/current/user-guide/".to_string()]
                ),
                (
                    test_file("shapes/AppTest.java"),
                    vec![
                        "https://example.com/shapes/guide".to_string(),
                        "https://example.com/shapes/empty".to_string()
                    ]
                ),
            ]
        );
        let line = facts.positions(Category::LineComment, 10);
        assert_eq!(
            line,
            vec![Site {
                file: test_file("shapes/AppTest.java"),
                position: Pos(6, 10),
                expected: Expected::Empty,
            }]
        );
        let block = facts.positions(Category::BlockComment, 10);
        let at: Vec<(PathBuf, Pos)> = block.into_iter().map(|s| (s.file, s.position)).collect();
        // Only a plain block comment is a site: the documentation comments are
        // left out, because a server completes their words to types and tags.
        assert_eq!(at, vec![(test_file("shapes/AppTest.java"), Pos(11, 17))]);
    }

    #[test]
    fn a_var_local_carries_its_inferred_type() {
        let Some(facts) = facts() else { return };
        let files = facts.var_files(10);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].file, test_file("shapes/AppTest.java"));
        assert_eq!(
            files[0].expected,
            vec![
                VarHint {
                    line: 9,
                    type_name: "ArrayList".into()
                },
                VarHint {
                    line: 24,
                    type_name: "Shape".into()
                },
            ]
        );
        let shapes = facts.decls().iter().find(|d| d.is_var).unwrap();
        assert_eq!(
            shapes.type_text.as_deref(),
            Some("java.util.ArrayList<shapes.Shape>")
        );
        assert!(facts.decls().iter().filter(|d| d.is_var).count() == 2);
    }

    #[test]
    fn a_test_method_is_found_by_its_annotation() {
        let Some(facts) = facts() else { return };
        let files = facts.test_files(10);
        assert_eq!(files.len(), 1);
        assert_eq!(
            (files[0].file.clone(), files[0].expected),
            (test_file("shapes/AppTest.java"), 2)
        );
        let area = facts
            .decls()
            .iter()
            .find(|d| d.sym == "shapes.Circle#area()")
            .unwrap();
        assert_eq!(area.annotations, vec!["java.lang.Override".to_string()]);
        let main = facts
            .decls()
            .iter()
            .find(|d| d.sym == "shapes.App#main(java.lang.String[])")
            .unwrap();
        assert!(main.annotations.is_empty());
    }

    #[test]
    fn inline_values_expect_the_method_locals_used_in_the_range() {
        let Some(facts) = facts() else { return };
        let sites = facts.positions(Category::LocalIdentifier, usize::MAX);
        let area = sites
            .iter()
            .find(|s| s.file == test_file("shapes/AppTest.java") && s.position == Pos(17, 12))
            .unwrap();
        // Stopped on `area`'s line: `shapes` is used above the range, `shape` in
        // another method, and `quoted`, `quote` and `block` only after the stop.
        assert_eq!(facts.inline_value_names(area, 12..22), vec!["area"]);
        assert!(facts.inline_value_names(area, 30..40).is_empty());
    }

    #[test]
    fn the_largest_list_is_asked_where_the_scope_is_largest() {
        let Some(facts) = facts() else { return };
        // `main`'s last statement sees five locals and the field `count`.
        assert_eq!(
            facts.largest_scopes(1),
            vec![Site {
                file: file("App.java"),
                position: Pos(17, 8),
                expected: Expected::Label("args".into()),
            }]
        );
        let all = facts.largest_scopes(usize::MAX);
        let size = |s: &Site| {
            let scope = facts
                .scopes()
                .iter()
                .find(|f| facts.absolute(&f.file) == s.file && f.pos == s.position)
                .unwrap();
            scope.locals.len() + scope.fields.len()
        };
        assert!(all.windows(2).all(|w| size(&w[0]) >= size(&w[1])));
    }

    #[test]
    fn a_member_select_lists_the_method_written_there() {
        let Some(facts) = facts() else { return };
        let sites = facts.positions(Category::MemberSelect, 100);
        let site = sites
            .iter()
            .find(|s| s.file == file("App.java") && s.position == Pos(13, 30))
            .unwrap();
        assert_eq!(site.expected, Expected::Label("area".into()));
        let select = facts
            .selects()
            .iter()
            .find(|s| s.pos == Pos(13, 30))
            .unwrap();
        assert!(select.members.contains(&"scaled".to_string()));
        assert!(
            !select.members.contains(&"radius".to_string()),
            "private to Circle"
        );
    }

    #[test]
    fn an_interface_lists_both_implementors() {
        let Some(facts) = facts() else { return };
        let sites = facts.positions(Category::InterfaceWithImplementors, 10);
        let expected = Site {
            file: file("Shape.java"),
            position: Pos(3, 17),
            expected: Expected::Implementors(vec![
                Location {
                    file: file("Figures.java"),
                    range: Span(2, 12, 2, 18),
                },
                Location {
                    file: file("Figures.java"),
                    range: Span(20, 12, 20, 18),
                },
            ]),
        };
        assert_eq!(sites, vec![expected]);
    }

    #[test]
    fn a_call_names_its_callee_and_its_dependents() {
        let Some(facts) = facts() else { return };
        let sites = facts.positions(Category::MethodWithCallers, 100);
        let area = sites
            .iter()
            .find(|s| s.file == file("Figures.java") && s.position == Pos(10, 18))
            .unwrap();
        let call = Location {
            file: file("App.java"),
            range: Span(13, 30, 13, 34),
        };
        assert_eq!(area.expected, Expected::Callers(vec![call.clone()]));
        // `Circle.area` implements `Shape.area`, so the call still resolves to
        // the interface's method after a signature edit, and javac breaks no
        // file (REQ-3994).
        assert!(facts.signature_edit_dependents(area).is_empty());
        let call_sites = facts.positions(Category::CallSite, 100);
        let at_call = call_sites
            .iter()
            .find(|s| s.position == Pos(13, 30))
            .unwrap();
        let Expected::Target(target) = &at_call.expected else {
            panic!("{at_call:?}")
        };
        assert_eq!(
            target.location,
            Some(Location {
                file: file("Figures.java"),
                range: Span(10, 18, 10, 22),
            })
        );
        assert_eq!(target.type_text.as_deref(), Some("double"));
        assert!(target.occurrences.contains(&call));
    }

    /// Methods javac matches to a supertype method, with or without `@Override`,
    /// beside a call among overloads and a control javac breaks.
    const OVERRIDE_MODELS: &str = "package p;

    interface Prop { boolean isRequired(); }

    abstract class PropBase implements Prop {
        public boolean isRequired() { return true; }
    }

    abstract class Reader<T> { abstract T read(String p); }

    class IntReader extends Reader<Integer> {
        @Override
        Integer read(String p) { return 1; }
    }

    class Base { static int make() { return 0; } }

    class Made extends Base { static int make() { return 1; } }

    class Writer {
        Writer writeAll(Object[] v) { return this; }
        Writer writeAll(Iterable<?> i) { return this; }
    }

    class Resolver { Object resolver() { return null; } }

    class Uses {
        void use(PropBase base, IntReader reader, Writer writer, Resolver resolver) {
            base.isRequired();
            reader.read(\"x\");
            Made.make();
            writer.writeAll(new Object[0]);
            resolver.resolver();
        }
    }
    ";

    /// REQ-3994: the oracle marks each method that implements, overrides or
    /// hides a supertype method, whether or not it carries `@Override`, and a
    /// signature edit picks only the method whose call javac then rejects.
    #[test]
    fn the_oracle_marks_overriding_methods_and_the_edit_skips_them() {
        let Some(_) = facts() else { return };
        let home = jdk_home().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("override-project");
        let source = project.join("src/main/java/p");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::create_dir_all(project.join(".vlie")).unwrap();
        std::fs::copy(
            fixture().join(".vlie/project.json"),
            project.join(".vlie/project.json"),
        )
        .unwrap();
        std::fs::write(source.join("Models.java"), OVERRIDE_MODELS).unwrap();
        let facts = derive_with(
            &vlie_core::OsProcessRunner,
            &project,
            &home,
            0,
            &dir.path().join("cache"),
        )
        .unwrap();
        let mut overriding: Vec<String> = facts
            .decls()
            .iter()
            .filter(|d| d.overrides)
            .map(|d| format!("{}#{}", d.owner, d.name))
            .collect();
        overriding.sort();
        assert_eq!(
            overriding,
            ["p.IntReader#read", "p.Made#make", "p.PropBase#isRequired"]
        );
        let resolver = facts.decls().iter().find(|d| d.name == "resolver").unwrap();
        let picked: Vec<Pos> = facts
            .positions(Category::SignatureEdit, 100)
            .iter()
            .map(|s| s.position)
            .collect();
        assert_eq!(picked, vec![resolver.name_range.start()]);
    }

    /// A project override, two JDK overrides and a label two loops name.
    const RENAME_MODELS: &str = "package p;

interface Shape { double area(); }

class Circle implements Shape, Comparable<Circle> {
    Circle() {}
    public double area() { return 1; }
    public int compareTo(Circle o) { return 0; }
    public String toString() { return \"c\"; }
}

class Loops {
    int count(int[][] grid) {
        int n = 0;
        outer:
        for (int[] row : grid) {
            for (int v : row) {
                if (v < 0) continue outer;
                if (v > 9) break outer;
                n++;
            }
        }
        return n;
    }
}
";

    const OUTER: &str = "package p;

public class Outer {
    public static class Inner {}
}
";

    const USES: &str = "package q;

import p.Outer.Inner;

class Uses {
    Inner inner;
}
";

    /// The facts of a scratch project holding `files`, each a path under
    /// `src/main/java` and its text.
    fn scratch_facts(dir: &Path, files: &[(&str, &str)]) -> Facts {
        let home = jdk_home().unwrap();
        let project = dir.join("scratch-project");
        std::fs::create_dir_all(project.join(".vlie")).unwrap();
        std::fs::copy(
            fixture().join(".vlie/project.json"),
            project.join(".vlie/project.json"),
        )
        .unwrap();
        for (path, text) in files {
            let path = project.join("src/main/java").join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        derive_with(
            &vlie_core::OsProcessRunner,
            &project,
            &home,
            0,
            &dir.join("cache"),
        )
        .unwrap()
    }

    /// REQ-3998, REQ-4010: the oracle reports each method's overridden methods
    /// with their origin, each type an import names, and each label with the
    /// `break` and `continue` naming it; rename picks no method overriding a
    /// JDK method.
    #[test]
    fn the_oracle_reports_overridden_methods_import_types_and_labels() {
        let Some(_) = facts() else { return };
        let dir = tempfile::tempdir().unwrap();
        let facts = scratch_facts(
            dir.path(),
            &[
                ("p/Models.java", RENAME_MODELS),
                ("p/Outer.java", OUTER),
                ("q/Uses.java", USES),
            ],
        );
        let overridden = |sym: &str| -> Vec<(String, String)> {
            let decl = facts.decls().iter().find(|d| d.sym == sym).unwrap();
            decl.overridden
                .iter()
                .map(|o| (o.sym.clone(), o.origin.clone()))
                .collect()
        };
        assert_eq!(
            overridden("p.Circle#area()"),
            [("p.Shape#area()".to_string(), "source".to_string())]
        );
        assert_eq!(
            overridden("p.Circle#compareTo(p.Circle)"),
            [(
                "java.lang.Comparable#compareTo(java.lang.Object)".to_string(),
                "jdk".to_string()
            )]
        );
        assert_eq!(
            overridden("p.Circle#toString()"),
            [("java.lang.Object#toString()".to_string(), "jdk".to_string())]
        );
        let import = facts
            .imports()
            .iter()
            .find(|i| i.name == "p.Outer.Inner")
            .unwrap();
        let types: Vec<(&str, Span)> = import
            .types
            .iter()
            .map(|t| (t.sym.as_str(), t.range))
            .collect();
        assert_eq!(
            types,
            [
                ("p.Outer", Span(2, 9, 2, 14)),
                ("p.Outer$Inner", Span(2, 15, 2, 20))
            ]
        );
        assert_eq!(facts.labels().len(), 1, "{:?}", facts.labels());
        let label = &facts.labels()[0];
        assert_eq!(
            (label.name.as_str(), label.name_range),
            ("outer", Span(14, 8, 14, 13))
        );
        assert_eq!(label.uses, [Span(17, 36, 17, 41), Span(18, 33, 18, 38)]);
        let renamed: Vec<Pos> = facts
            .rename_positions(Category::DeclarationName, usize::MAX)
            .iter()
            .map(|s| s.position)
            .collect();
        assert!(renamed.contains(&Pos(6, 18)), "area: {renamed:?}");
        assert!(!renamed.contains(&Pos(7, 15)), "compareTo: {renamed:?}");
        assert!(!renamed.contains(&Pos(8, 18)), "toString: {renamed:?}");
    }

    #[test]
    fn a_removed_import_breaks_each_use_of_its_type() {
        let Some(facts) = facts() else { return };
        let imports = facts.positions(Category::ImportedType, 10);
        let list = imports.iter().find(|s| s.position == Pos(3, 17)).unwrap();
        let uses = facts.removed_import_errors(list);
        assert_eq!(
            uses,
            vec![Location {
                file: file("App.java"),
                range: Span(9, 8, 9, 12),
            }]
        );
        assert!(facts.error_lines(&file("App.java")).is_empty());
    }

    #[test]
    fn every_category_draws_the_same_sites_twice() {
        let Some(facts) = facts() else { return };
        for category in Category::ALL {
            let once = facts.positions(category, 3);
            assert_eq!(once, facts.positions(category, 3), "{category:?}");
            assert!(once.len() <= 3);
        }
        for category in [
            Category::StaticSelect,
            Category::MethodReference,
            Category::LambdaParameterSelect,
            Category::GenericChain,
            Category::UnqualifiedName,
            Category::ConstructorCall,
            Category::JavadocTag,
            Category::StringLiteral,
            Category::LineComment,
            Category::BlockComment,
            Category::OverrideSite,
            Category::OverloadedCall,
            Category::LocalIdentifier,
            Category::GenericLocal,
            Category::JdkType,
            Category::PrivateMember,
            Category::TypeHierarchy,
            Category::SourceFile,
        ] {
            assert!(
                !facts.positions(category, 1).is_empty(),
                "{category:?} found nothing"
            );
        }
    }

    #[test]
    fn the_rule_spreads_across_the_sorted_sites() {
        let Some(facts) = facts() else { return };
        let all = facts.positions(Category::LocalIdentifier, usize::MAX);
        let three = facts.positions(Category::LocalIdentifier, 3);
        assert!(all.len() > 3);
        assert_eq!(three.first(), all.first());
        assert_eq!(three.last(), all.last());
        assert_eq!(three[1], all[(all.len() - 1) / 2]);
        let ordered = all
            .windows(2)
            .all(|w| (&w[0].file, w[0].position) < (&w[1].file, w[1].position));
        assert!(ordered);
    }

    #[test]
    fn the_files_on_disk_name_the_expected_symbols() {
        let Some(facts) = facts() else { return };
        let small = facts.smallest_class_file().unwrap();
        assert_eq!(small.file, file("Shape.java"));
        assert_eq!(
            small.expected,
            Expected::Symbols(vec!["Shape".into(), "area".into(), "scaled".into()])
        );
        assert_eq!(
            facts.largest_file(5000).unwrap().file,
            test_file("shapes/AppTest.java")
        );
    }

    #[test]
    fn a_second_derive_reads_the_cache() {
        let Some(facts) = facts() else { return };
        let home = jdk_home().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let first = derive_with(
            &vlie_core::OsProcessRunner,
            &fixture(),
            &home,
            0,
            cache.path(),
        )
        .unwrap();
        let written: Vec<PathBuf> = std::fs::read_dir(cache.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(written.len(), 1, "{written:?}");
        let name = written[0]
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert!(
            name.starts_with("facts-project-") && name.ends_with(".jsonl"),
            "{name}"
        );
        let modified = std::fs::metadata(&written[0]).unwrap().modified().unwrap();
        let again = derive_with(
            &vlie_core::OsProcessRunner,
            &fixture(),
            &home,
            0,
            cache.path(),
        )
        .unwrap();
        assert_eq!(again, first);
        assert_eq!(&again, facts);
        assert_eq!(
            std::fs::metadata(&written[0]).unwrap().modified().unwrap(),
            modified
        );
    }

    #[test]
    fn unresolved_symbols_over_the_threshold_fail_naming_the_project() {
        let Some(_) = facts() else { return };
        let home = jdk_home().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("broken-project");
        let source = project.join("src/main/java/p");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::create_dir_all(project.join(".vlie")).unwrap();
        std::fs::copy(
            fixture().join(".vlie/project.json"),
            project.join(".vlie/project.json"),
        )
        .unwrap();
        std::fs::write(
            source.join("A.java"),
            "package p;\nclass A { Missing m; }\n",
        )
        .unwrap();
        let cache = dir.path().join("cache");
        let error = derive_with(&vlie_core::OsProcessRunner, &project, &home, 0, &cache)
            .unwrap_err()
            .to_string();
        assert!(error.contains("broken-project"), "{error}");
        assert!(error.contains("--max-unresolved 0"), "{error}");
        let allowed = derive_with(&vlie_core::OsProcessRunner, &project, &home, 1, &cache).unwrap();
        assert_eq!(allowed.summary().unresolved, 1);
        assert_eq!(allowed.error_lines(&source.join("A.java")), vec![1]);
    }
}

mod install {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use vlie_bench_harness::install::{
        InstallRunner, JdkPin, JdkPlatform, ensure_in, ensure_jdk_in, fetch_within, jdk_pin,
        jdk_release, platform_key, prune_in, root,
    };
    use vlie_bench_harness::servers::{Description, validate_download};

    const JDK_PIN: &str =
        include_str!("../../../../crates/tools/vlie-bench-harness/servers/jdk.toml");

    /// The digest of the file at `path`, computed here rather than by the
    /// installer under test.
    fn digest(path: &Path) -> String {
        use sha2::Digest as _;
        sha2::Sha256::digest(fs::read(path).unwrap())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// A description of a server shipped as the archive at `archive`, a
    /// `file://` URL, pinned to `sha256`.
    fn description(archive: &Path, sha256: &str) -> Description {
        let text = format!(
            r#"
            name = "Fake"
            version = "1.0.0"
            license = "MIT"
            jvm = false
            diagnostics_delay = "none"
            [install]
            kind = "archive"
            url = "file://{}"
            sha256 = "{sha256}"
            strip = 1
            entry = "bin/fake-*"
            [launch]
            args = ["{{install}}/bin/fake"]
            [transport]
            kind = "stdio"
            [settings]
            [state]
            persists = false
            [import]
            kind = "self"
            "#,
            archive.display()
        );
        Description::parse("fake", &text).unwrap()
    }

    /// A `.tar.gz` holding `fake/bin/fake-1`, built in `dir`.
    fn archive(dir: &Path) -> PathBuf {
        let source = dir.join("source");
        fs::create_dir_all(source.join("fake/bin")).unwrap();
        fs::write(source.join("fake/bin/fake-1"), "#!/bin/sh\n").unwrap();
        let archive = dir.join("fake.tar.gz");
        let status = Command::new("tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(&source)
            .arg("fake")
            .status()
            .unwrap();
        assert!(status.success());
        archive
    }

    /// A host that takes the connection and says nothing would hold the run
    /// up for ever.
    #[test]
    fn a_download_that_stands_still_fails() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/server.tar.gz", listener.local_addr().unwrap());
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("server.tar.gz");
        assert!(fetch_within(&url, &to, 1, &InstallRunner).is_err());
        assert!(!to.exists());
    }

    /// BUG-0960: a body the server sends gzip-encoded, as the Visual Studio
    /// Marketplace sends a package, is saved decoded.
    #[test]
    fn a_gzip_encoded_download_is_saved_decoded() {
        use std::io::{BufRead, BufReader, Write};
        let dir = tempfile::tempdir().unwrap();
        let plain = dir.path().join("package");
        fs::write(&plain, "the package").unwrap();
        let encoded = Command::new("gzip").arg("-c").arg(&plain).output().unwrap();
        assert!(encoded.status.success());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            while request.read_line(&mut line).unwrap() > 2 {
                line.clear();
            }
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                encoded.stdout.len()
            );
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(&encoded.stdout).unwrap();
        });
        let saved = dir.path().join("saved");
        let url = format!("http://{address}/vspackage");
        fetch_within(&url, &saved, 60, &InstallRunner).unwrap();
        server.join().unwrap();
        assert_eq!(fs::read(&saved).unwrap(), b"the package");
    }

    #[test]
    fn a_checksum_mismatch_is_refused_and_the_download_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let archive = archive(dir.path());
        let wrong = "1".repeat(64);
        let root = dir.path().join("install");
        let error = ensure_in(
            &root,
            &description(&archive, &wrong),
            dir.path(),
            None,
            &InstallRunner,
        )
        .unwrap_err()
        .to_string();
        let actual = digest(&archive);
        assert!(error.contains(&wrong) && error.contains(&actual), "{error}");
        assert!(!root.join("fake/1.0.0.download").exists());
        assert!(!root.join("fake/1.0.0").exists());
    }

    #[test]
    fn an_installed_version_is_not_downloaded_again() {
        let dir = tempfile::tempdir().unwrap();
        let archive = archive(dir.path());
        let sha = digest(&archive);
        let root = dir.path().join("install");
        let desc = description(&archive, &sha);
        let installed = ensure_in(&root, &desc, dir.path(), None, &InstallRunner).unwrap();
        assert_eq!(installed, root.join("fake/1.0.0"));
        assert!(installed.join("bin/fake-1").is_file());
        assert_eq!(
            desc.entry(&installed).unwrap(),
            installed.join("bin/fake-1")
        );
        // With the archive gone, only the marker can make this succeed.
        fs::remove_file(&archive).unwrap();
        assert_eq!(
            ensure_in(&root, &desc, dir.path(), None, &InstallRunner).unwrap(),
            installed
        );
    }

    #[test]
    fn a_failed_build_leaves_no_installation() {
        let dir = tempfile::tempdir().unwrap();
        let archive = archive(dir.path());
        let sha = digest(&archive);
        let root = dir.path().join("install");
        let mut desc = description(&archive, &sha);
        desc.install.build = vec![vec!["false".to_string()]];
        assert!(ensure_in(&root, &desc, dir.path(), None, &InstallRunner).is_err());
        assert!(!root.join("fake/1.0.0").exists());
    }

    #[test]
    fn prune_removes_versions_no_description_pins() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for path in [
            "fake/1.0.0",
            "fake/0.9.0",
            "gone/2.0.0",
            "jdk/jdk-25+1",
            "jdk/jdk-24+1",
        ] {
            fs::create_dir_all(root.join(path)).unwrap();
            fs::write(root.join(path).join("file"), "12345").unwrap();
        }
        let desc = description(Path::new("/nowhere.tar.gz"), &"0".repeat(64));
        let removed = prune_in(root, &[desc], "jdk-25+1").unwrap();
        assert_eq!(removed, 15);
        assert!(root.join("fake/1.0.0").exists());
        assert!(!root.join("fake/0.9.0").exists());
        assert!(!root.join("gone").exists());
        assert!(root.join("jdk/jdk-25+1").exists());
        assert!(!root.join("jdk/jdk-24+1").exists());
    }

    #[test]
    fn the_jdk_pin_covers_every_platform_with_a_checksum() {
        let pin = jdk_pin().unwrap();
        for key in ["macos-aarch64", "macos-x64", "linux-x64", "linux-aarch64"] {
            let platform = &pin.platforms[key];
            validate_download(key, &platform.download()).unwrap();
        }
        assert_eq!(pin.platforms["macos-aarch64"].home, "Contents/Home");
        assert!(platform_key().contains('-'));
        assert!(jdk_release().unwrap().starts_with("jdk-25"));
    }

    #[test]
    fn a_pinned_jdk_installs_from_its_archive() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        fs::create_dir_all(source.join("jdk-25/bin")).unwrap();
        fs::write(source.join("jdk-25/bin/java"), "").unwrap();
        let archive = dir.path().join("jdk.tar.gz");
        assert!(
            Command::new("tar")
                .arg("-czf")
                .arg(&archive)
                .arg("-C")
                .arg(&source)
                .arg("jdk-25")
                .status()
                .unwrap()
                .success()
        );
        let pin = JdkPin {
            vendor: "Test".to_string(),
            release: "jdk-25+0".to_string(),
            source: String::new(),
            platforms: BTreeMap::from([(
                platform_key(),
                JdkPlatform {
                    url: format!("file://{}", archive.display()),
                    sha256: Some(digest(&archive)),
                    strip: 1,
                    home: String::new(),
                },
            )]),
        };
        let root = dir.path().join("install");
        let home = ensure_jdk_in(&root, &pin, &InstallRunner).unwrap();
        assert!(home.join("bin/java").is_file());
        assert_eq!(ensure_jdk_in(&root, &pin, &InstallRunner).unwrap(), home);
        // A JDK whose files were removed is installed again, not returned.
        fs::remove_file(home.join("bin/java")).unwrap();
        assert_eq!(ensure_jdk_in(&root, &pin, &InstallRunner).unwrap(), home);
        assert!(home.join("bin/java").is_file());
    }

    #[test]
    fn an_unknown_key_of_a_jdk_platform_is_refused() {
        let pin = JDK_PIN.replacen("sha256 =", "sha265 = \"\"\nsha256 =", 1);
        assert_ne!(pin, JDK_PIN);
        let error = toml::from_str::<JdkPin>(&pin).err().unwrap().to_string();
        assert!(error.contains("sha265"), "{error}");
    }

    /// A cache that can't be read isn't one with nothing to remove.
    #[test]
    fn pruning_a_cache_that_cannot_be_read_fails() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("install");
        assert_eq!(prune_in(&file, &[], "jdk-25+1").unwrap(), 0);
        fs::write(&file, "").unwrap();
        assert!(prune_in(&file, &[], "jdk-25+1").is_err());
    }

    #[test]
    fn the_install_root_is_under_the_user_cache() {
        assert!(root().ends_with("vlie/bench/install"));
    }
}

mod framing {
    use std::time::Duration;

    use serde_json::json;

    use std::time::Instant;
    use vlie_bench_harness::lsp_client::{
        WaitError,
        framing::{Frame, Framer, frame_header},
    };
    use vlie_bench_harness_tests::lsp::frame;

    fn fed(framer: &mut Framer, chunk: &[u8], at: Instant) -> Vec<Frame> {
        let mut frames = Vec::new();
        framer.feed(chunk, at, &mut frames).unwrap();
        frames
    }

    #[test]
    fn a_frame_split_across_reads_takes_its_first_and_last_read_instants() {
        let mut framer = Framer::default();
        let bytes = frame(&json!({"id": 1, "result": "x"}));
        let start = Instant::now();
        let later = start + Duration::from_millis(30);
        assert!(fed(&mut framer, &bytes[..5], start).is_empty());
        let frames = fed(&mut framer, &bytes[5..], later);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].first, start);
        assert_eq!(frames[0].last, later);
    }

    #[test]
    fn two_frames_in_one_read_both_take_that_reads_instant() {
        let mut framer = Framer::default();
        let mut bytes = frame(&json!({"id": 1}));
        bytes.extend(frame(&json!({"id": 2})));
        let at = Instant::now();
        let frames = fed(&mut framer, &bytes, at);
        assert_eq!(frames.len(), 2);
        assert!(frames.iter().all(|f| f.first == at && f.last == at));
    }

    /// However the stream is cut, it holds the same bodies, and a frame that
    /// starts in the read that ends another takes that read's instant.
    #[test]
    fn every_cut_of_a_stream_yields_the_same_frames() {
        let bodies = [json!({"id": 1}), json!({"id": 2, "result": "\u{e9}"})];
        let first = frame(&bodies[0]);
        let bytes = [first.clone(), frame(&bodies[1])].concat();
        let start = Instant::now();
        let later = start + Duration::from_millis(30);
        for cut in 1..bytes.len() {
            let mut framer = Framer::default();
            let mut frames = fed(&mut framer, &bytes[..cut], start);
            frames.extend(fed(&mut framer, &bytes[cut..], later));
            let read: Vec<serde_json::Value> = frames
                .iter()
                .map(|f| serde_json::from_slice(&f.body).unwrap())
                .collect();
            assert_eq!(read, bodies, "cut at {cut}");
            let second = if cut <= first.len() { later } else { start };
            assert_eq!(frames[1].first, second, "cut at {cut}");
        }
    }

    #[test]
    fn a_header_name_matches_in_any_case() {
        assert_eq!(
            frame_header(b"content-length: 2\r\n\r\n{}"),
            Ok(Some((21, 2)))
        );
        assert_eq!(frame_header(b"Content-Length: 2\r\n"), Ok(None));
    }

    /// The frames before a broken header still answer their requests.
    #[test]
    fn the_frames_before_a_broken_header_are_delivered() {
        let mut bytes = frame(&json!({"id": 1}));
        bytes.extend(b"Content-Length: x\r\n\r\n{}");
        let mut frames = Vec::new();
        let framing = Framer::default().feed(&bytes, Instant::now(), &mut frames);
        assert_eq!(framing, Err(WaitError::Malformed));
        assert_eq!(frames.len(), 1);
    }
}

mod outbox {
    use serde_json::json;

    use std::io::Write;
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::time::{Duration, Instant};
    use vlie_bench_harness::lsp_client::{WaitError, outbox::Outbox};

    /// A server that reads nothing holds a send up to its limit and no
    /// longer, and the message it left unread still goes first.
    #[test]
    fn a_message_a_server_never_reads_ends_at_the_limit() {
        struct Held {
            release: Receiver<()>,
            taken: Sender<Vec<u8>>,
        }

        impl Write for Held {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                let _ = self.release.recv();
                let _ = self.taken.send(bytes.to_vec());
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let (open, release) = channel();
        let (taken, written) = channel();
        let mut outbox = Outbox::new(
            Held { release, taken },
            std::sync::Arc::new(vlie_bench_harness::lsp_client::SystemEventClock),
        );
        outbox.queue(&json!("one"));
        let short = Duration::from_millis(20);
        assert_eq!(outbox.flush(short), Err(WaitError::Timeout));
        outbox.queue(&json!("two"));
        assert_eq!(outbox.flush(short), Err(WaitError::Timeout));
        // Taken first: the writer may stamp "two" as soon as `open` is gone.
        let unblocked = Instant::now();
        drop(open);
        assert!(outbox.flush(Duration::from_secs(5)).unwrap() >= unblocked);
        let bodies: Vec<String> = written
            .try_iter()
            .map(|frame| String::from_utf8(frame).unwrap())
            .collect();
        assert_eq!(
            bodies,
            [
                "Content-Length: 5\r\n\r\n\"one\"",
                "Content-Length: 5\r\n\r\n\"two\""
            ]
        );
    }
}

#[cfg(unix)]
mod process {
    use serde_json::{Value, json};
    use std::io::{BufReader, Write};
    use std::net::{TcpListener, TcpStream};
    use std::process::Command;
    use std::time::Duration;
    use vlie_bench_harness::lsp_client::Client;
    use vlie_bench_harness_tests::lsp::{frame, read_frame};

    #[test]
    fn finish_checked_reports_a_nonzero_exit_after_shutdown() {
        const CHILD: &str = "VLIE_BENCH_BAD_EXIT_SOCKET";
        if let Some(address) = std::env::var_os(CHILD) {
            let mut input = BufReader::new(TcpStream::connect(address.to_str().unwrap()).unwrap());
            let request = read_frame(&mut input).unwrap();
            assert_eq!(request["method"], "shutdown");
            let response = json!({"jsonrpc": "2.0", "id": request["id"], "result": null});
            input.get_mut().write_all(&frame(&response)).unwrap();
            assert_eq!(read_frame(&mut input).unwrap()["method"], "exit");
            return;
        }
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", "\"$@\" && exit 7", "sh"])
            .arg(std::env::current_exe().unwrap())
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .env(CHILD, address.to_string());
        let client = Client::spawn_socket(
            command,
            None,
            listener,
            Duration::from_secs(2),
            Box::new(|_| Value::Null),
        )
        .unwrap();
        let error = client.finish_checked(Duration::from_secs(2)).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("LSP server exited with exit status: 7")
        );
    }
}

mod tree {
    use sysinfo::Pid;
    use vlie_bench_harness::lsp_client::tree::{Running, Tree};

    fn running(pid: u32, parent: u32, start: u64) -> Running {
        Running {
            pid: Pid::from_u32(pid),
            parent: Some(Pid::from_u32(parent)),
            start,
        }
    }

    fn pids(mut pids: Vec<Pid>) -> Vec<u32> {
        pids.sort();
        pids.into_iter().map(Pid::as_u32).collect()
    }

    #[test]
    fn a_tree_holds_what_its_root_started_and_nothing_beside_it() {
        let mut tree = Tree::new(Pid::from_u32(10), 5);
        let machine = [
            running(1, 0, 0),
            running(10, 1, 5),
            running(12, 11, 7),
            running(11, 10, 6),
            running(20, 1, 6),
        ];
        assert_eq!(pids(tree.grow(&machine)), [11, 12]);
        assert!(tree.grow(&machine).is_empty());
    }

    /// Its parent has exited, so another process is its parent now.
    #[test]
    fn a_member_with_a_new_parent_stays_and_so_does_what_it_starts() {
        let mut tree = Tree::new(Pid::from_u32(10), 5);
        tree.grow(&[running(10, 1, 5), running(11, 10, 6), running(12, 11, 7)]);
        let later = [running(10, 1, 5), running(12, 1, 7), running(13, 12, 8)];
        assert_eq!(pids(tree.grow(&later)), [13]);
    }

    /// The number of a member that exited can go to a process that has
    /// nothing to do with the tree.
    #[test]
    fn a_process_that_reuses_a_members_number_starts_nothing_in_the_tree() {
        let mut tree = Tree::new(Pid::from_u32(10), 5);
        tree.grow(&[running(10, 1, 5), running(11, 10, 6)]);
        let later = [running(10, 1, 5), running(11, 1, 90), running(12, 11, 91)];
        assert!(tree.grow(&later).is_empty());
        assert!(tree.members().any(|m| m == (Pid::from_u32(11), 6)));
    }
}

mod record {
    use std::path::Path;
    use vlie_bench_harness::record::revision;

    /// The revision is that of the directory asked for, not of the one the
    /// benchmark runs from, which can be another project's checkout.
    #[test]
    fn a_revision_is_that_of_the_checkout_asked_for() {
        let outside = tempfile::tempdir().unwrap();
        assert_eq!(revision(outside.path()), "unknown");
        assert_ne!(revision(Path::new(env!("CARGO_MANIFEST_DIR"))), "unknown");
    }
}

mod sampler {
    use std::time::{Duration, Instant};
    use vlie_bench_harness::sampler::{Reader, Sampler};

    #[test]
    fn the_sampler_reads_its_own_process_tree() {
        let sampler = Sampler::start(std::process::id());
        // A loaded machine can delay the sampler by any amount, so wait for
        // the readings themselves; the test runner's time limit bounds this.
        while sampler.samples().len() < 2 {
            let running = sampler.is_running();
            assert!(running, "the sampler thread ended early");
            std::thread::sleep(Duration::from_millis(10));
        }
        let samples = sampler.stop();
        assert!(samples.len() >= 2, "{} samples", samples.len());
        assert!(samples.iter().all(|s| s.resident > 0));
    }

    #[cfg(unix)]
    #[test]
    fn a_child_process_counts_in_the_tree() {
        let mut child = std::process::Command::new("sleep")
            .arg("5")
            .spawn()
            .unwrap();
        let resident = |root| Reader::new(root).unwrap().read().unwrap().resident;
        let alone = resident(child.id());
        let tree = resident(std::process::id());
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(alone > 0);
        assert!(tree > alone);
    }

    /// The kernel lists each thread beside the processes, with the memory
    /// of the whole process, so a reading that takes a thread for a child
    /// counts that memory once per thread. The child is this test again.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_threads_of_a_process_add_nothing_to_its_memory() {
        use std::io::{BufRead as _, BufReader, Read as _, Write as _};
        use std::process::{Command, Stdio};

        const CHILD: &str = "VLIE_BENCH_SAMPLER_THREADS";
        const THREADS: usize = 16;
        if std::env::var_os(CHILD).is_some() {
            for _ in 0..THREADS {
                std::thread::spawn(std::thread::park);
            }
            writeln!(std::io::stdout(), "\nthreads started").unwrap();
            // The parent closes the input when it has its reading.
            let _ = std::io::stdin().read(&mut [0]);
            return;
        }
        let name = std::thread::current().name().unwrap().to_string();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &name, "--nocapture"])
            .env(CHILD, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let started = BufReader::new(child.stdout.take().unwrap())
            .lines()
            .map_while(Result::ok)
            .any(|line| line == "threads started");
        assert!(started, "the child ended before it started its threads");
        let sampled = Reader::new(child.id()).unwrap().read().unwrap().resident;
        let status = std::fs::read_to_string(format!("/proc/{}/status", child.id())).unwrap();
        let field = |name: &str| -> u64 {
            let line = status.lines().find_map(|l| l.strip_prefix(name)).unwrap();
            line.split_whitespace().next().unwrap().parse().unwrap()
        };
        drop(child.stdin.take());
        child.wait().unwrap();
        assert!(field("Threads:") > THREADS as u64, "{status}");
        let resident = field("VmRSS:") * 1024;
        assert!(
            sampled < 2 * resident,
            "sampled {sampled} bytes of a process that holds {resident}"
        );
    }

    /// A crashed server that nobody waited for is still listed, with no
    /// memory, which isn't a reading of a server that gave its memory back.
    #[cfg(unix)]
    #[test]
    fn a_root_that_exited_has_no_reading() {
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let mut reader = Reader::new(child.id()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut reading = reader.read();
        while reading.is_some() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
            reading = reader.read();
        }
        child.wait().unwrap();
        assert_eq!(reading, None);
    }

    /// A build tool that has exited used its processor time all the same, so
    /// the total never falls below what was read.
    #[cfg(unix)]
    #[test]
    fn the_time_a_child_used_stays_after_it_exits() {
        let mut child = std::process::Command::new("sh")
            .args(["-c", "while :; do :; done"])
            .spawn()
            .unwrap();
        let mut reader = Reader::new(std::process::id()).unwrap();
        let used = |reader: &Reader| -> u64 {
            reader
                .cpu_times()
                .filter(|((pid, _), _)| pid.as_u32() == child.id())
                .map(|(_, ms)| ms)
                .sum()
        };
        while used(&reader) < 200 {
            reader.read().unwrap();
            std::thread::sleep(Duration::from_millis(10));
        }
        let while_running = reader.read().unwrap().cpu_ms;
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(reader.read().unwrap().cpu_ms >= while_running);
    }
}

mod summary {
    use vlie_bench_harness::summary::append;

    #[test]
    fn a_summary_keeps_what_earlier_steps_wrote() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("summary.md");
        append(&path, "## First\n").unwrap();
        append(&path, "## Second\n").unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "## First\n## Second\n"
        );
        assert!(append(&dir.path().join("missing/summary.md"), "").is_err());
    }
}
