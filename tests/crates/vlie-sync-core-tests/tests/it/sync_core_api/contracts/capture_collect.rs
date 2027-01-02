// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::path::Path;
    use std::path::PathBuf;
    use vlie_sync_core::{
        ProjectConfig,
        capture::{CapturedClass, CapturedCompilation, collect::*},
    };
    use vlie_test_mocks::capture_collection::MemoryCaptureCollection;

    /// ADR-0545: a compilation whose output lies under no module's
    /// directory belongs to the build's only module, and to none when the
    /// build has several.
    #[test]
    fn a_compilation_outside_every_module_belongs_to_the_only_one() {
        let root = Path::new("/p");
        let source = MemoryCaptureCollection::new(root);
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
            ModuleDirs::of(&one, root, &source)
                .module(&compilation)
                .as_deref(),
            Some(":example")
        );
        let two: ProjectConfig = serde_json::from_str(
            r#"{"version": 2, "modules": [
                {"id": ":a", "path": "/p/a", "source_roots": []},
                {"id": ":b", "path": "/p/b", "source_roots": []}]}"#,
        )
        .unwrap();
        assert_eq!(
            ModuleDirs::of(&two, root, &source).module(&compilation),
            None
        );
    }

    #[test]
    fn a_generated_class_outside_the_project_or_badly_named_is_dropped() {
        let root = Path::new("/virtual/build");
        let source = MemoryCaptureCollection::new(root);
        let class = root.join("out/p/Gen.class");
        source
            .files
            .borrow_mut()
            .file(&class, [0xCA, 0xFE, 0xBA, 0xBE]);
        source.files.borrow_mut().file("/etc/hosts", "outside");
        source
            .files
            .borrow_mut()
            .file(root.join("A.java"), "not a class");
        let line = |name: &str, file: &Path| serde_json::json!({"generated": name, "file": file.to_string_lossy()});
        let sources = Sources::under(root, &source);
        let kept = checked_class(&line("p.Gen", &class), &sources).unwrap();
        assert_eq!(kept.name, "p.Gen");
        assert!(checked_class(&line("p.Gen;rm", &class), &sources).is_none());
        assert!(checked_class(&line("p.Gen", Path::new("/etc/hosts")), &sources).is_none());
        assert!(checked_class(&line("p.Gen", &root.join("A.java")), &sources).is_none());
    }

    #[test]
    fn a_line_outside_the_project_or_of_a_foreign_key_is_dropped() {
        let root = Path::new("/virtual/build");
        let source = MemoryCaptureCollection::new(root);
        let file = root.join("A.java");
        source.files.borrow_mut().file(&file, "class A {}\n");
        source.files.borrow_mut().file("/etc/hosts", "outside");
        let mut sources = Sources::under(root, &source);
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
        let root = Path::new("/virtual/build");
        let source = MemoryCaptureCollection::new(root);
        let file = root.join("A.java");
        source.files.borrow_mut().file(&file, "class A {}\n");
        let mut sources = Sources::under(root, &source);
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
        let root = Path::new("/virtual/build");
        let source = MemoryCaptureCollection::new(root);
        let file = root.join("A.java");
        source.files.borrow_mut().file(&file, "one\n");
        let mut sources = Sources::under(root, &source);
        let diagnostic = serde_json::json!({"key":"compiler.err.x", "kind":"ERROR", "message":"m", "file":file, "line":1, "column":1});
        let hash = checked(&diagnostic, &mut sources).unwrap().text_hash;
        source.files.borrow_mut().file(&file, "two\n");
        assert_eq!(checked(&diagnostic, &mut sources).unwrap().text_hash, hash);
    }

    /// A compilation belongs to the innermost module above its files, also
    /// when the model names the module through a link.
    #[test]
    fn a_compilation_belongs_to_the_innermost_module() {
        let real = Path::new("/virtual/real");
        let source = MemoryCaptureCollection::new(real);
        source.files.borrow_mut().directory(real.join("a/b/src"));
        let link = Path::new("/virtual/link");
        source.files.borrow_mut().link(link, real);
        let config: ProjectConfig = serde_json::from_str(
            r#"{"version": 4, "modules": [
                {"id": ":a", "path": "a", "source_roots": []},
                {"id": ":a:b", "path": "a/b", "source_roots": []}
            ]}"#,
        )
        .unwrap();
        let of = |file: PathBuf| {
            ModuleDirs::of(&config, link, &source).module(&CapturedCompilation {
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

    #[test]
    fn canonical_source_aliases_share_the_first_capture_observation() {
        let root = Path::new("/virtual/build");
        let source = MemoryCaptureCollection::new(root);
        let canonical = root.join("A.java");
        let alias = root.join("Alias.java");
        source.files.borrow_mut().file(&canonical, "one\n");
        source.files.borrow_mut().link(&alias, &canonical);
        let mut sources = Sources::under(root, &source);
        let diagnostic = |file: &Path| serde_json::json!({"key":"compiler.err.x", "kind":"ERROR", "file":file, "line":1, "column":1});
        let first = checked(&diagnostic(&canonical), &mut sources).unwrap();
        source.files.borrow_mut().file(&canonical, "two\n");
        let second = checked(&diagnostic(&alias), &mut sources).unwrap();
        assert_eq!(first, second);
        assert_eq!(*source.reads.borrow(), std::slice::from_ref(&canonical));
        CaptureCollectionSource::remove_file(&source, &canonical).unwrap();
        assert_eq!(
            checked(&diagnostic(&canonical), &mut sources).unwrap(),
            first
        );
    }
}

#[test]
fn disk_and_memory_capture_collection_share_file_and_record_contract() {
    use std::io::Read;
    use vlie_sync_core::capture::{
        CaptureKit, CapturedModel,
        collect::{CaptureCollectionSource, DiskCaptureCollection},
    };
    use vlie_test_mocks::capture_collection::MemoryCaptureCollection;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let capture_dir = root.join("capture");
    std::fs::create_dir(&capture_dir).unwrap();
    let file = capture_dir.join("a.jsonl");
    std::fs::write(&file, "capture").unwrap();
    let memory = MemoryCaptureCollection::new(&root);
    memory.files.borrow_mut().file(&file, "capture");
    for source in [
        &DiskCaptureCollection as &dyn CaptureCollectionSource,
        &memory,
    ] {
        let kit = CaptureKit {
            home: Default::default(),
            wrapper: Default::default(),
            dir: capture_dir.clone(),
            jdk: Default::default(),
        };
        assert_eq!(
            source.entries(&capture_dir).unwrap(),
            std::slice::from_ref(&file)
        );
        assert!(source.held(&kit).contains(std::ffi::OsStr::new("a.jsonl")));
        assert!(source.is_regular(&file));
        assert_eq!(
            vlie_project_model::trust::strip_verbatim_prefix(&source.canonicalize(&file).unwrap()),
            vlie_project_model::trust::strip_verbatim_prefix(&file)
        );
        assert!(!source.is_regular(&capture_dir));
        let mut contents = String::new();
        Read::read_to_string(&mut source.open_regular(&file).unwrap(), &mut contents).unwrap();
        assert_eq!(contents, "capture");
        assert!(source.open_regular(&capture_dir).is_err());
        assert!(source.open_regular(&capture_dir.join("missing")).is_err());
        let record = CapturedModel {
            version: vlie_sync_core::capture::CAPTURED_VERSION,
            disabled: true,
            ..Default::default()
        };
        assert!(source.load_record(&root).is_none());
        source.write_record(&root, &record).unwrap();
        assert_eq!(source.load_record(&root), Some(record));
        source
            .write_record(&root, &CapturedModel::default())
            .unwrap();
        assert!(source.load_record(&root).is_none());
        assert!(source.remove_file(&capture_dir).is_err());
        source.remove_file(&file).unwrap();
        assert!(source.remove_file(&file).is_err());
        assert!(source.entries(&capture_dir).unwrap().is_empty());
        source.discard_capture(&kit);
        assert!(source.entries(&capture_dir).is_err());
    }
}
