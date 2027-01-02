// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The configuration files a plugin reads with a class: those of its file's
//! directory and the directories above, each with the files it imports, and
//! the lists the extensions of a file give its body checks.

use std::sync::Arc;

use salsa::Setter;
use smol_str::SmolStr;
use vlie_extension_abi::{self as api, LocalKind, PluginOutput};
use vlie_extension_declarations::extensions::{
    extension_helpers, extension_local_types, extension_sneaky_throws_annotations,
    extension_stripped_elements, java_declarations,
};
use vlie_salsa::{ExtensionConfigFile, ExtensionConfigFiles, Language, SourceFile, TestDb};
use vlie_test_mocks::MockExtensionHost;

use crate::support::*;

/// The file at `path`, with `path` as its text, importing `imports`.
fn config(path: &str, imports: &[&str]) -> ExtensionConfigFile {
    let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
    ExtensionConfigFile {
        dir: dir.into(),
        name: name.into(),
        text: Arc::from(path),
        imports: imports.iter().map(|&path| path.into()).collect(),
    }
}

/// A Java file at `path` in a project at `root` with `files`, and `imported`
/// which only an import names.
struct Project {
    db: TestDb,
    file: SourceFile,
    host: Arc<MockExtensionHost>,
}

impl Project {
    fn new(
        root: &str,
        path: &str,
        files: Vec<ExtensionConfigFile>,
        imported: Vec<ExtensionConfigFile>,
    ) -> Self {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at(path, "class C {}", Language::Java);
        db.seal_workspace();
        let mut reader = extension("reader", &[]);
        reader.config_files = vec!["a.config".into(), "b.config".into()];
        let host = Arc::new(MockExtensionHost::new(vec![reader]));
        host.script("reader", "C", Ok(PluginOutput::default()));
        install(&mut db, &host);
        let input =
            ExtensionConfigFiles::new(db.db(), root.into(), Arc::from(files), Arc::from(imported));
        db.db_mut().set_extension_config_files(input);
        Project { db, file, host }
    }

    /// The files the plugin read with the class, nearest first, or `None`
    /// when it wasn't asked about it.
    fn read(&self) -> Option<Vec<api::ConfigFile>> {
        java_declarations(self.db.db(), self.file);
        Some(self.host.class_read_by("reader", "C")?.config)
    }

    fn texts(&self) -> Vec<String> {
        let files = self.read().unwrap_or_default();
        files.iter().map(|file| file.text.to_string()).collect()
    }
}

#[test]
fn a_class_is_read_with_the_files_of_its_directory_and_those_above() {
    let project = Project::new(
        "/repo",
        "/repo/src/p/C.java",
        [
            "/repo/a.config",
            "/repo/src/a.config",
            "/repo/src/p/a.config",
            "/repo/src/p/b.config",
            "/repo/src/p/c.config",
            "/repo/src/q/a.config",
            "/repo/src/p/deeper/a.config",
            "/repo/src/pq/a.config",
            "/a.config",
            "/repo2/a.config",
        ]
        .map(|path| config(path, &[]))
        .into(),
        Vec::new(),
    );
    let read = project.read().expect("the plugin reads the class");
    let found: Vec<_> = read
        .iter()
        .map(|file| (file.dir.as_str(), &*file.text))
        .collect();
    assert_eq!(
        found,
        [
            ("src/p", "/repo/src/p/a.config"),
            ("src/p", "/repo/src/p/b.config"),
            ("src", "/repo/src/a.config"),
            ("", "/repo/a.config"),
        ]
    );
}

/// The search ends at the project root, however the root is written, and a
/// file outside it reads nothing.
#[test]
fn the_project_root_bounds_the_search() {
    let everywhere = || -> Vec<ExtensionConfigFile> {
        [
            "a.config",
            "/a.config",
            "/repo/a.config",
            "/repo/src/a.config",
            "src/a.config",
        ]
        .map(|path| config(path, &[]))
        .into()
    };
    for (root, path, expected) in [
        (
            "/repo",
            "/repo/src/C.java",
            &["/repo/src/a.config", "/repo/a.config"][..],
        ),
        (
            "/repo/",
            "/repo/src/C.java",
            &["/repo/src/a.config", "/repo/a.config"],
        ),
        ("/repo/src", "/repo/src/C.java", &["/repo/src/a.config"]),
        ("/repo", "/repo/C.java", &["/repo/a.config"]),
        ("/repo", "/repo2/C.java", &[]),
        ("/repo", "/other/C.java", &[]),
        ("/repo", "/C.java", &[]),
        ("/repo", "src/C.java", &[]),
        // A project given by relative paths has an empty root.
        ("", "src/C.java", &["src/a.config", "a.config"]),
        ("", "C.java", &["a.config"]),
    ] {
        let mut files = everywhere();
        if root.is_empty() {
            // `a.config` and `/a.config` are one directory's file there.
            files.retain(|file| !file.text.starts_with('/'));
        } else {
            files.retain(|file| file.text.starts_with('/'));
        }
        let project = Project::new(root, path, files, Vec::new());
        assert_eq!(project.texts(), expected, "{path} in {root:?}");
    }
    // At the root of the file system a path has nothing before its slash.
    for (path, expected) in [
        ("/C.java", &["/a.config"][..]),
        ("/repo/C.java", &["/repo/a.config", "/a.config"]),
        ("C.java", &["/a.config"]),
        ("src/C.java", &[]),
    ] {
        let files = ["/a.config", "/repo/a.config", "src/a.config"]
            .map(|path| config(path, &[]))
            .into();
        let project = Project::new("/", path, files, Vec::new());
        assert_eq!(project.texts(), expected, "{path} in /");
    }
}

/// An imported file comes before the file that imports it, as lombok reads
/// it, each once, and a path that names nothing adds nothing.
#[test]
fn imports_come_depth_first_each_once() {
    let imported_by = |imports: &[&str], imported: &[(&str, &[&str])]| -> Vec<String> {
        let project = Project::new(
            "/r",
            "/r/C.java",
            vec![
                config("/r/a.config", imports),
                config("/r/sub/a.config", &["/i/x"]),
            ],
            imported
                .iter()
                .map(|(path, imports)| config(path, imports))
                .collect(),
        );
        let read = project.read().expect("the plugin reads the class");
        let [file] = &read[..] else {
            panic!("one file: {read:?}");
        };
        for import in &file.imports {
            assert_eq!(&*import.text, import.path, "the text of the file itself");
        }
        file.imports.iter().map(|i| i.path.to_string()).collect()
    };
    for (what, imports, imported, expected) in [
        ("none", &[][..], &[("/i/x", &[][..])][..], &[][..]),
        (
            "in the order written",
            &["/i/y", "/i/x"],
            &[("/i/x", &[]), ("/i/y", &[])],
            &["/i/y", "/i/x"],
        ),
        (
            "a chain",
            &["/i/x"],
            &[("/i/x", &["/i/y"]), ("/i/y", &["/i/z"]), ("/i/z", &[])],
            &["/i/z", "/i/y", "/i/x"],
        ),
        (
            "a file imported twice",
            &["/i/x", "/i/y"],
            &[("/i/x", &["/i/z"]), ("/i/y", &["/i/z"]), ("/i/z", &[])],
            &["/i/z", "/i/x", "/i/y"],
        ),
        (
            "a cycle",
            &["/i/x"],
            &[("/i/x", &["/i/y"]), ("/i/y", &["/i/x"])],
            &["/i/y", "/i/x"],
        ),
        (
            "the file itself",
            &["/r/a.config", "/i/x"],
            &[("/i/x", &["/r/a.config"])],
            &["/i/x"],
        ),
        (
            "a missing file",
            &["/i/gone", "/i/x"],
            &[("/i/x", &["/i/gone"])],
            &["/i/x"],
        ),
        (
            "another configuration file",
            &["/r/sub/a.config"],
            &[("/i/x", &[])],
            &["/i/x", "/r/sub/a.config"],
        ),
    ] {
        assert_eq!(imported_by(imports, imported), expected, "{what}");
    }
}

/// Over any graph of imports, a file has what a depth-first walk reaches,
/// each after all it imports that no earlier one did.
#[test]
fn any_graph_of_imports_is_walked_depth_first() {
    fn walk(at: &str, graph: &[(String, Vec<String>)], seen: &mut Vec<String>) -> Vec<String> {
        let mut found = Vec::new();
        let imports = graph.iter().find(|(path, _)| path == at);
        for import in imports.map_or(&[][..], |(_, imports)| imports) {
            if seen.contains(import) {
                continue;
            }
            seen.push(import.clone());
            found.extend(walk(import, graph, seen));
            if graph.iter().any(|(path, _)| path == import) {
                found.push(import.clone());
            }
        }
        found
    }
    for seed in 0..120 {
        let draw = &mut Draw(seed);
        // The last name is of no file.
        let names: Vec<String> = std::iter::once("/r/a.config".to_owned())
            .chain((0..6).map(|at| format!("/i/{at}")))
            .collect();
        let graph: Vec<_> = names[..6]
            .iter()
            .map(|name| (name.clone(), draw.list(3, |draw| draw.one_of(&names))))
            .collect();
        let mut files: Vec<_> = graph
            .iter()
            .map(|(path, imports)| {
                config(
                    path,
                    &imports.iter().map(String::as_str).collect::<Vec<_>>(),
                )
            })
            .collect();
        let imported = files.split_off(1);
        let project = Project::new("/r", "/r/C.java", files, imported);
        let read = project.read().expect("the plugin reads the class");
        let found: Vec<_> = read[0].imports.iter().map(|i| i.path.to_string()).collect();
        let expected = walk(&names[0], &graph, &mut vec![names[0].clone()]);
        assert_eq!(found, expected, "seed {seed}: {graph:?}");
    }
}

/// Each configuration file has all it imports, also what a nearer one
/// imports too.
#[test]
fn each_file_has_its_own_imports() {
    let project = Project::new(
        "/r",
        "/r/p/C.java",
        vec![
            config("/r/p/a.config", &["/i/x"]),
            config("/r/a.config", &["/i/x"]),
        ],
        vec![config("/i/x", &[])],
    );
    let counts: Vec<_> = project
        .read()
        .expect("the plugin reads the class")
        .iter()
        .map(|file| file.imports.len())
        .collect();
    assert_eq!(counts, [1, 1]);
}

/// A chain of imports as long as a file can list costs no stack.
#[test]
fn a_long_chain_of_imports_is_read_without_recursion() {
    let depth = 20_000;
    let path = |at: usize| format!("/i/{at}");
    let chain = (0..depth)
        .map(|at| config(&path(at), &[path(at + 1).as_str()]))
        .collect();
    let project = Project::new(
        "/r",
        "/r/C.java",
        vec![config("/r/a.config", &["/i/0"])],
        chain,
    );
    let read = project.read().expect("the plugin reads the class");
    let imports = &read[0].imports;
    assert_eq!(imports.len(), depth);
    assert_eq!(imports[0].path, path(depth - 1));
    assert_eq!(imports[depth - 1].path, "/i/0");
}

/// A plugin that names a configuration file reads every class it finds one
/// for, and one without the file only those with its annotations.
#[test]
fn a_configuration_file_shows_a_plugin_every_class() {
    let source = "class Plain { class In {} } @p.Gen class Marked {}";
    for (names, files, expected) in [
        (&["a.config"][..], true, &["In", "Marked", "Plain"][..]),
        (&["a.config"], false, &["Marked"]),
        (&["other.config"], true, &["Marked"]),
        (&[], true, &["Marked"]),
    ] {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at("/r/C.java", source, Language::Java);
        db.seal_workspace();
        let mut reader = extension("reader", &["p.Gen"]);
        reader.config_files = names.iter().map(|&name| name.into()).collect();
        let host = Arc::new(MockExtensionHost::new(vec![reader]));
        install(&mut db, &host);
        if files {
            let input = ExtensionConfigFiles::new(
                db.db(),
                "/r".into(),
                Arc::from([config("/r/a.config", &[])]),
                Arc::from([]),
            );
            db.db_mut().set_extension_config_files(input);
        }
        java_declarations(db.db(), file);
        let mut asked: Vec<_> = host
            .recorded_calls()
            .into_iter()
            .map(|(_, class)| class)
            .collect();
        asked.sort();
        assert_eq!(asked, expected, "{names:?}, a file: {files}");
        let config = host
            .class_read_by("reader", "Marked")
            .expect("the annotated class")
            .config;
        assert_eq!(
            config.len(),
            usize::from(asked.len() == 3),
            "a plugin sees no file it doesn't name"
        );
    }
}

/// An edit to a configuration file asks the plugin again in the directories
/// below it and nowhere else.
#[test]
fn an_edit_to_a_configuration_file_reruns_only_the_files_below_it() {
    let executed = Executed::default();
    let mut db = executed.database();
    let (near, _) = db.add_file_at("/r/p/C.java", "class C {}", Language::Java);
    let (far, _) = db.add_file_at("/r/q/D.java", "class D {}", Language::Java);
    db.seal_workspace();
    let mut reader = extension("reader", &[]);
    reader.config_files = vec!["a.config".into()];
    let host = Arc::new(MockExtensionHost::new(vec![reader]));
    for class in ["C", "D"] {
        host.script("reader", class, Ok(PluginOutput::default()));
    }
    install(&mut db, &host);
    let files = |near: &str| -> Arc<[ExtensionConfigFile]> {
        let mut file = config("/r/p/a.config", &[]);
        file.text = Arc::from(near);
        Arc::from([file, config("/r/q/a.config", &[])])
    };
    let input = ExtensionConfigFiles::new(db.db(), "/r".into(), files("old"), Arc::from([]));
    db.db_mut().set_extension_config_files(input);
    let queries = ["extension_config", "plugin_outputs", "java_declarations"];
    java_declarations(db.db(), near);
    java_declarations(db.db(), far);

    input.set_files(db.db_mut()).to(files("new"));
    assert_eq!(
        executed.during(&queries, || {
            java_declarations(db.db(), far);
        }),
        [("extension_config", 1)]
    );
    assert_eq!(
        executed.during(&queries, || {
            java_declarations(db.db(), near);
        }),
        [("extension_config", 1), ("plugin_outputs", 1)],
        "the plugin's answer is the same, so the declarations stand"
    );
    let read = host.class_read_by("reader", "C").expect("the class");
    assert_eq!(&*read.config[0].text, "new");

    // A file without a plugin that reads configuration asks for none.
    install(
        &mut db,
        &Arc::new(MockExtensionHost::new(vec![extension("other", &["p.Gen"])])),
    );
    assert_eq!(
        executed.during(&["extension_config"], || {
            java_declarations(db.db(), near);
        }),
        []
    );
}

/// Three extensions, the second disabled, each with its own list of each
/// kind.
fn with_lists(db: &mut TestDb) {
    let info = |id: &str| {
        let named = |kind: &str| -> SmolStr { format!("{id}.{kind}").into() };
        api::ExtensionInfo {
            local_types: vec![
                (named("Val"), LocalKind::Final),
                (named("Var"), LocalKind::Mutable),
            ],
            helpers: vec![named("Helper")],
            stripped_elements: vec!["onMethod".into(), "onParam".into()],
            sneaky_throws_annotations: vec![named("Sneaky")],
            ..extension(id, &[&format!("{id}.A"), &format!("{id}.B")])
        }
    };
    let host = MockExtensionHost::new(vec![info("one"), info("two"), info("three")]);
    activate(db, &Arc::new(host), &[], &["two"]);
}

/// What the body checks read comes from the extensions that run, in their
/// order, and from a Java file alone.
#[test]
fn the_lists_of_a_file_come_from_its_enabled_extensions() {
    let mut db = TestDb::new();
    let (java, _) = db.add_java("class C {}");
    let (kotlin, _) = db.add_kotlin("class K");
    db.seal_workspace();
    with_lists(&mut db);
    let names = |list: &[SmolStr]| -> Vec<String> { list.iter().map(|n| n.to_string()).collect() };
    let db = db.db();
    assert_eq!(
        extension_local_types(db, java)[..],
        [
            ("one.Val", LocalKind::Final),
            ("one.Var", LocalKind::Mutable),
            ("three.Val", LocalKind::Final),
            ("three.Var", LocalKind::Mutable),
        ]
        .map(|(name, kind)| (SmolStr::new(name), kind))
    );
    assert_eq!(
        names(extension_helpers(db, java)),
        ["one.Helper", "three.Helper"]
    );
    assert_eq!(
        names(extension_sneaky_throws_annotations(db, java)),
        ["one.Sneaky", "three.Sneaky"]
    );
    let stripped: Vec<String> = extension_stripped_elements(db, java)
        .iter()
        .map(|(annotation, element)| format!("{annotation}#{element}"))
        .collect();
    assert_eq!(
        stripped,
        [
            "one.A#onMethod",
            "one.A#onParam",
            "one.B#onMethod",
            "one.B#onParam",
            "three.A#onMethod",
            "three.A#onParam",
            "three.B#onMethod",
            "three.B#onParam",
        ]
    );
    assert!(extension_local_types(db, kotlin).is_empty());
    assert!(extension_helpers(db, kotlin).is_empty());
    assert!(extension_sneaky_throws_annotations(db, kotlin).is_empty());
    assert!(extension_stripped_elements(db, kotlin).is_empty());
}

/// The lists depend on the extensions and not on the text of the file, and
/// each stays as it is when a plugin's code changes alone.
#[test]
fn an_edit_to_a_file_recomputes_none_of_its_lists() {
    let executed = Executed::default();
    let mut db = executed.database();
    let (file, _) = db.add_java("class C {}");
    db.seal_workspace();
    with_lists(&mut db);
    let lists = [
        "extension_local_types",
        "extension_helpers",
        "extension_sneaky_throws_annotations",
        "extension_stripped_elements",
    ];
    let read = |db: &TestDb| {
        extension_local_types(db.db(), file);
        extension_helpers(db.db(), file);
        extension_sneaky_throws_annotations(db.db(), file);
        extension_stripped_elements(db.db(), file);
    };
    assert_eq!(
        executed.during(&lists, || read(&db)),
        lists.map(|list| (list, 1))
    );
    db.set_file_text(file, "class C { void m() {} }");
    assert_eq!(executed.during(&lists, || read(&db)), []);

    let mut changed = extension("one", &["one.A"]);
    changed.helpers = vec!["one.Other".into()];
    activate(
        &mut db,
        &Arc::new(MockExtensionHost::new(vec![changed])),
        &[],
        &[],
    );
    assert_eq!(
        executed.during(&lists, || read(&db)),
        lists.map(|list| (list, 1))
    );
    assert_eq!(extension_helpers(db.db(), file)[..], ["one.Other"]);
}
