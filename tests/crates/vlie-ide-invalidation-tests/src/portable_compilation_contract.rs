// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use salsa::Setter as _;
use smol_str::SmolStr;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use vlie_ide_invalidation::portable::portable;
use vlie_salsa::{
    ClassOutputDirectory, Compilation, CompilationId, KotlinPluginConfig, KotlincOptions,
    ModuleAssignments, PatchArchive, PlatformArchive, TestDb,
};

/// A compilation whose every path is below `root`, spelled as a build
/// tool on Windows does.
fn compilation_at(root: &str) -> Compilation {
    let below = |path: &str| PathBuf::from(format!(r"{root}\{path}"));
    let id = CompilationId {
        module: root.replace('\\', "/").into(),
        name: "main".into(),
    };
    let coordinates = vlie_salsa::MavenCoordinates {
        gav: "g:lib:1".into(),
        classifier: None,
    };
    Compilation {
        friend_compilations: vec![id.clone()],
        kmp_depends_on: vec![id.clone()],
        kotlinc: Some(Arc::new(KotlincOptions {
            friend_paths: vec![below(r"build\classes")],
            plugins: vec![KotlinPluginConfig {
                id: format!(r"{root}\plugin.jar").into(),
                options: vec![format!(r"plugin:p:out={root}\build").into()],
            }],
            raw_args: vec![format!(r"-Xfriend-paths={root}\build\classes")],
            ..KotlincOptions::default()
        })),
        coordinates: Arc::new([(below("lib.jar"), coordinates)].into()),
        archives: Some([below("lib.jar"), PathBuf::from(r"C:\m2\a.jar")].into()),
        kmp_source_sets: Arc::new([(below("kmp.jar"), Arc::from([]))].into()),
        depends_on: vec![id],
        platform: Some(PlatformArchive {
            path: below(r"jdk\lib\modules"),
            release: Some(21),
        }),
        kotlin_platform: Some(PlatformArchive {
            path: below(r"jdk\lib\modules"),
            release: None,
        }),
        patches: [PatchArchive {
            module: "java.base".into(),
            path: below("patch.jar"),
        }]
        .into(),
        class_output_dir: ClassOutputDirectory::Present(below(r"build\classes\java\main")),
        ..Compilation::default()
    }
}

/// Two Windows checkouts whose build names every path with backslashes
/// give one value, although a fingerprint formats it with escapes, and
/// the root the database holds is the canonical one with its prefix.
#[test]
fn a_compilation_reads_alike_in_two_windows_checkouts() {
    let at = |drive_path: &str| {
        let root = SmolStr::new(format!(r"\\?\{}", drive_path.replace('\\', "/")));
        let mut db = TestDb::new();
        let assignments = ModuleAssignments::new(db.db(), BTreeMap::new(), BTreeMap::new());
        assignments
            .set_workspace_roots(db.db_mut())
            .to([root].into_iter().collect());
        db.db_mut().set_module_assignments(assignments);
        portable(db.db()).compilation(&compilation_at(drive_path))
    };
    let main = at(r"C:\w\main");
    assert_eq!(main, at(r"C:\w\sibling"));
    let text = format!("{main:?}");
    assert!(
        !text.contains("main\\\\") && !text.contains(r"C:\\w"),
        "{text}"
    );
    assert!(text.contains(r"C:\\m2\\a.jar"), "{text}");
}

#[test]
fn roots_have_distinct_markers_and_longest_matches_first() {
    let mut db = TestDb::new();
    let roots = ModuleAssignments::new(db.db(), BTreeMap::new(), BTreeMap::new());
    roots
        .set_workspace_roots(db.db_mut())
        .to(["/workspace".into(), "/workspace/nested".into()].into());
    db.db_mut().set_module_assignments(roots);
    let value = portable(db.db());
    assert_eq!(value.text("/workspace/src/A.java"), "\0\x30/src/A.java");
    assert_eq!(
        value.text("/workspace/nested/src/A.java"),
        "\0\x31/src/A.java"
    );
    assert_eq!(
        value.text("--input=/workspace-other/file"),
        "--input=/workspace-other/file"
    );
    assert_eq!(
        value.text("/workspace/a:/workspace/nested/b"),
        "\0\x30/a:\0\x31/b"
    );
}

#[test]
fn no_roots_leaves_paths_borrowed_and_names_unchanged() {
    let db = TestDb::new();
    let value = portable(db.db());
    assert!(matches!(
        value.text("/work/main"),
        std::borrow::Cow::Borrowed("/work/main")
    ));
    assert_eq!(value.name(&SmolStr::new("/work/main")), "/work/main");
    let compilation = compilation_at(r"C:\w\main");
    assert_eq!(value.compilation(&compilation), compilation);
}

#[test]
fn config_paths_are_portable_but_config_text_and_names_are_unchanged() {
    let mut db = TestDb::new();
    let roots = ModuleAssignments::new(db.db(), BTreeMap::new(), BTreeMap::new());
    roots
        .set_workspace_roots(db.db_mut())
        .to(["/work/main".into()].into());
    db.db_mut().set_module_assignments(roots);
    let original = vlie_salsa::ExtensionConfigFile {
        dir: "/work/main/src".into(),
        name: "plugin.conf".into(),
        text: Arc::from("path=/work/main/data"),
        imports: [
            SmolStr::new("/work/main/global.conf"),
            SmolStr::new("elsewhere.conf"),
        ]
        .into(),
    };
    let rewritten = portable(db.db()).config_file(&original);
    assert_eq!(rewritten.dir, "\0\x30/src");
    assert_eq!(rewritten.name, original.name);
    assert_eq!(rewritten.text, original.text);
    assert_eq!(
        rewritten.imports.as_ref(),
        [
            SmolStr::new("\0\x30/global.conf"),
            SmolStr::new("elsewhere.conf")
        ]
    );
}

#[test]
fn absent_and_unknown_compiler_output_directories_stay_distinct() {
    let db = TestDb::new();
    for directory in [ClassOutputDirectory::Absent, ClassOutputDirectory::Unknown] {
        let compilation = Compilation {
            class_output_dir: directory,
            ..Compilation::default()
        };
        let rewritten = portable(db.db()).compilation(&compilation);
        assert_eq!(rewritten.class_output_dir, compilation.class_output_dir);
        assert!(rewritten.kotlinc.is_none());
        assert!(rewritten.archives.is_none());
    }
}

#[test]
fn stored_ranges_accept_boundaries_and_reject_invalid_wire_values() {
    use rowan::TextRange;
    use serde::{Deserialize, Serialize};
    use vlie_ide_invalidation::portable::stored_range;

    #[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
    struct Stored(#[serde(with = "stored_range")] TextRange);

    for (start, end) in [(0, 0), (0, u32::MAX), (u32::MAX, u32::MAX), (3, 10)] {
        let range = Stored(TextRange::new(start.into(), end.into()));
        let json = format!("[{start},{end}]");
        assert_eq!(serde_json::to_string(&range).unwrap(), json);
        assert_eq!(serde_json::from_str::<Stored>(&json).unwrap(), range);
    }
    for json in [
        "[4,3]",
        "[-1,0]",
        "[0,4294967296]",
        "[1]",
        "[1,2,3]",
        "null",
        "\"0,1\"",
    ] {
        assert!(serde_json::from_str::<Stored>(json).is_err(), "{json}");
    }
}

#[test]
fn path_candidates_in_plain_text_respect_component_boundaries() {
    let mut db = TestDb::new();
    let roots = ModuleAssignments::new(db.db(), BTreeMap::new(), BTreeMap::new());
    roots
        .set_workspace_roots(db.db_mut())
        .to(["/a/work".into()].into());
    db.db_mut().set_module_assignments(roots);
    let portable = portable(db.db());
    for (before, after) in [
        ("/a/work", "\0\x30"),
        ("-Dout=/a/work/build/classes", "-Dout=\0\x30/build/classes"),
        ("\"/a/work/lib.jar\"", "\"\0\x30/lib.jar\""),
        ("/a/work/src;/a/work/out", "\0\x30/src;\0\x30/out"),
        ("file:/a/work/path", "file:\0\x30/path"),
        ("/a/working", "/a/working"),
        ("relative/a/work/file", "relative/a/work/file"),
        ("prefix/a/work/file", "prefix/a/work/file"),
        ("/a/work-other/file", "/a/work-other/file"),
        ("/a/work.other", "/a/work.other"),
    ] {
        assert_eq!(portable.text(before), after, "{before}");
    }
}

#[test]
fn volume_and_relative_roots_do_not_replace_arbitrary_paths() {
    let mut db = TestDb::new();
    let roots = ModuleAssignments::new(db.db(), BTreeMap::new(), BTreeMap::new());
    roots
        .set_workspace_roots(db.db_mut())
        .to(["/".into(), r"C:\".into(), "relative".into()].into());
    db.db_mut().set_module_assignments(roots);
    let portable = portable(db.db());
    for text in [
        "/usr/library.jar",
        r"C:\sdk\library.jar",
        "relative/path",
        "-Dpath=relative/path",
    ] {
        assert!(matches!(portable.text(text), std::borrow::Cow::Borrowed(value) if value == text));
    }
}

#[cfg(unix)]
#[test]
fn paths_with_non_unicode_components_keep_their_original_bytes() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let mut db = TestDb::new();
    let roots = ModuleAssignments::new(db.db(), BTreeMap::new(), BTreeMap::new());
    roots
        .set_workspace_roots(db.db_mut())
        .to(["/a/work".into()].into());
    db.db_mut().set_module_assignments(roots);
    let raw = PathBuf::from(OsString::from_vec(b"/a/work/non-utf8-\xff.jar".to_vec()));
    let compilation = Compilation {
        archives: Some([raw.clone(), "/a/work/ordinary.jar".into()].into()),
        class_output_dir: ClassOutputDirectory::Present(raw.clone()),
        ..Compilation::default()
    };
    let result = portable(db.db()).compilation(&compilation);
    assert_eq!(
        result.archives.as_deref().unwrap(),
        [raw.clone(), PathBuf::from("\0\x30/ordinary.jar")]
    );
    assert_eq!(result.class_output_dir, ClassOutputDirectory::Present(raw));
}

#[test]
fn portable_compilation_keeps_coordinates_platform_release_and_logical_names() {
    let mut db = TestDb::new();
    let roots = ModuleAssignments::new(db.db(), BTreeMap::new(), BTreeMap::new());
    roots
        .set_workspace_roots(db.db_mut())
        .to(["/a/work".into()].into());
    db.db_mut().set_module_assignments(roots);
    let compilation = Compilation {
        coordinates: Arc::new(
            [(
                PathBuf::from("/a/work/lib.jar"),
                vlie_salsa::MavenCoordinates {
                    gav: "g:library:1".into(),
                    classifier: Some("tests".into()),
                },
            )]
            .into(),
        ),
        platform: Some(PlatformArchive {
            path: "/a/work/jdk/modules".into(),
            release: Some(21),
        }),
        class_output_dir: ClassOutputDirectory::Present("/a/work/classes".into()),
        patches: [PatchArchive {
            module: "java.base".into(),
            path: "/a/work/patch.jar".into(),
        }]
        .into(),
        friend_compilations: vec![CompilationId {
            module: "/a/work/friend".into(),
            name: "main".into(),
        }],
        kmp_depends_on: vec![CompilationId {
            module: "/a/work/common".into(),
            name: "metadata".into(),
        }],
        depends_on: vec![CompilationId {
            module: "external".into(),
            name: "release".into(),
        }],
        ..Compilation::default()
    };
    let result = portable(db.db()).compilation(&compilation);
    let coordinates = &result.coordinates[&PathBuf::from("\0\x30/lib.jar")];
    assert_eq!(coordinates.gav, "g:library:1");
    assert_eq!(coordinates.classifier.as_deref(), Some("tests"));
    assert_eq!(
        result.platform,
        Some(PlatformArchive {
            path: "\0\x30/jdk/modules".into(),
            release: Some(21)
        })
    );
    assert_eq!(
        result.class_output_dir,
        ClassOutputDirectory::Present("\0\x30/classes".into())
    );
    assert_eq!(
        result.patches[0],
        PatchArchive {
            module: "java.base".into(),
            path: "\0\x30/patch.jar".into()
        }
    );
    assert_eq!(
        result.friend_compilations[0],
        CompilationId {
            module: "\0\x30/friend".into(),
            name: "main".into()
        }
    );
    assert_eq!(
        result.kmp_depends_on[0],
        CompilationId {
            module: "\0\x30/common".into(),
            name: "metadata".into()
        }
    );
    assert_eq!(result.depends_on, compilation.depends_on);
    assert_eq!(result.target_platform, compilation.target_platform);
}
