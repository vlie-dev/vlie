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
        kotlin_output_dirs: [below(r"build\classes\kotlin\main")].into(),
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
