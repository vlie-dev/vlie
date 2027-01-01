// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::path::Path;
    #[cfg(unix)]
    use std::path::PathBuf;
    use vlie_sync_core::{
        ProjectConfig,
        capture::{CapturedClass, CapturedCompilation, collect::*},
    };

    /// ADR-0545: a compilation whose output lies under no module's
    /// directory belongs to the build's only module, and to none when the
    /// build has several.
    #[test]
    fn a_compilation_outside_every_module_belongs_to_the_only_one() {
        let root = Path::new("/p");
        let compilation = CapturedCompilation {
            output: Some("/p/out/classes".into()),
            ..CapturedCompilation::default()
        };
        let one: ProjectConfig = serde_json::from_str(
            r#"{"version": 2, "modules": [
                {"id": ":example", "path": "/p/src", "source_roots": []}]}"#,
        )
        .unwrap();
        assert_eq!(
            ModuleDirs::of(&one, root).module(&compilation).as_deref(),
            Some(":example")
        );
        let two: ProjectConfig = serde_json::from_str(
            r#"{"version": 2, "modules": [
                {"id": ":a", "path": "/p/a", "source_roots": []},
                {"id": ":b", "path": "/p/b", "source_roots": []}]}"#,
        )
        .unwrap();
        assert_eq!(ModuleDirs::of(&two, root).module(&compilation), None);
    }

    #[test]
    fn a_generated_class_outside_the_project_or_badly_named_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let class = root.join("out").join("p").join("Gen.class");
        std::fs::create_dir_all(class.parent().unwrap()).unwrap();
        std::fs::write(&class, [0xCA, 0xFE, 0xBA, 0xBE]).unwrap();
        let line = |name: &str, file: &Path| serde_json::json!({"generated": name, "file": file.to_string_lossy()});
        let sources = Sources::under(&root);
        let kept = checked_class(&line("p.Gen", &class), &sources).unwrap();
        assert_eq!(kept.name, "p.Gen");
        assert!(checked_class(&line("p.Gen;rm", &class), &sources).is_none());
        assert!(checked_class(&line("p.Gen", Path::new("/etc/hosts")), &sources).is_none());
        assert!(checked_class(&line("p.Gen", &root.join("A.java")), &sources).is_none());
    }

    #[test]
    fn a_line_outside_the_project_or_of_a_foreign_key_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let file = root.join("A.java");
        std::fs::write(&file, "class A {}\n").unwrap();
        let mut sources = Sources::under(root);
        let line = |key: &str, file: &str, line: u32| {
            serde_json::json!({
                "key": key, "kind": "ERROR", "file": file, "line": line, "column": 1,
                "message": "Error!\u{7}", "processor": "p.Proc"
            })
        };
        let kept = checked(
            &line("compiler.err.proc.messager", &file.to_string_lossy(), 1),
            &mut sources,
        )
        .unwrap();
        assert_eq!(kept.message, "Error!");
        assert_eq!(kept.processor.as_deref(), Some("p.Proc"));
        assert_eq!(
            kept.text_hash,
            Some(vlie_core::ContentHash::of("class A {}\n").to_string())
        );
        let outside = line("compiler.err.proc.messager", "/etc/hosts", 1);
        assert!(checked(&outside, &mut sources).is_none());
        assert!(checked(&line("rm -rf", &file.to_string_lossy(), 1), &mut sources).is_none());
        assert!(
            checked(
                &line("compiler.err.proc.messager", &file.to_string_lossy(), 9),
                &mut sources
            )
            .is_none()
        );
        let compilation_level = serde_json::json!({
            "key": "compiler.warn.proc.unclosed.type.files", "kind": "WARNING", "message": "[A]"
        });
        assert!(
            checked(&compilation_level, &mut sources)
                .unwrap()
                .file
                .is_none()
        );
    }

    /// A line or column past the largest one a record holds is out of the
    /// text, not the small number its lower bits spell.
    #[test]
    fn a_position_too_large_for_the_record_is_dropped() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("A.java");
        std::fs::write(&file, "class A {}\n").unwrap();
        let mut sources = Sources::under(tmp.path());
        let mut position = |line: u64, column: u64, offset: u64| {
            checked(
                &serde_json::json!({
                    "key": "compiler.err.x", "kind": "ERROR", "message": "m",
                    "file": file, "line": line, "column": column, "offset": offset,
                }),
                &mut sources,
            )
        };
        let wraps_to_one = (1 << 32) + 1;
        assert!(position(1, 1, 0).is_some());
        assert_eq!(position(wraps_to_one, 1, 0), None);
        assert_eq!(position(1, wraps_to_one, 0), None);
        assert_eq!(position(1, 1, wraps_to_one).unwrap().offset, None);
    }

    /// javac ends a line at a line feed, a carriage return or both together,
    /// so a file of old line ends keeps the diagnostics of its later lines.
    #[test]
    fn lines_are_counted_as_javac_counts_them() {
        assert_eq!(line_count(b""), 1);
        assert_eq!(line_count(b"a\nb\n"), 3);
        assert_eq!(line_count(b"a\r\nb\r\n"), 3);
        assert_eq!(line_count(b"a\rb\r"), 3);
    }

    /// A source is read once however many diagnostics name it: a file that
    /// changes meanwhile gives all of them the text the first one saw.
    #[test]
    fn a_source_is_read_once_for_all_its_diagnostics() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("A.java");
        std::fs::write(&file, "one\n").unwrap();
        let mut sources = Sources::under(tmp.path());
        let diagnostic = serde_json::json!({"key":"compiler.err.x", "kind":"ERROR", "message":"m", "file":file, "line":1, "column":1});
        let hash = checked(&diagnostic, &mut sources).unwrap().text_hash;
        std::fs::write(&file, "two\n").unwrap();
        assert_eq!(checked(&diagnostic, &mut sources).unwrap().text_hash, hash);
    }

    /// A compilation belongs to the innermost module above its files, also
    /// when the model names the module through a link.
    #[cfg(unix)]
    #[test]
    fn a_compilation_belongs_to_the_innermost_module() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().canonicalize().unwrap().join("real");
        std::fs::create_dir_all(real.join("a/b/src")).unwrap();
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let config: ProjectConfig = serde_json::from_str(
            r#"{"version": 4, "modules": [
                {"id": ":a", "path": "a", "source_roots": []},
                {"id": ":a:b", "path": "a/b", "source_roots": []}
            ]}"#,
        )
        .unwrap();
        let of = |file: PathBuf| {
            ModuleDirs::of(&config, &link).module(&CapturedCompilation {
                generated: vec![CapturedClass {
                    name: "G".into(),
                    file: file.to_string_lossy().into_owned(),
                }],
                ..CapturedCompilation::default()
            })
        };
        assert_eq!(of(real.join("a/b/src/G.class")).as_deref(), Some(":a:b"));
        assert_eq!(of(real.join("a/G.class")).as_deref(), Some(":a"));
        assert_eq!(of(real.join("G.class")), None);
    }
}
