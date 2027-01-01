// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlied_engine::scope::*;

#[test]
fn path_scope_work_depends_on_path_depth_not_target_count() {
    let _cache = crate::engine_test_cache();
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let model = serde_json::json!({"version":2,"working_set":[":app"],"modules":[
        {"id":":app","path":".","source_roots":[{"path":"app","kind":"source","language":"java"}],"dependencies":[]},
        {"id":":lib","path":".","source_roots":[{"path":"lib","kind":"source","language":"java"}],"dependencies":[]}
    ]});
    std::fs::create_dir(root.join(".vlie")).unwrap();
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    for (path, text) in [
        ("app/p/A.java", "package p; class A {}\n"),
        ("lib/q/B.java", "package q; class B {}\n"),
        ("lib/q/C.java", "package q; class C {}\n"),
    ] {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    let (loaded, _) = vlied_engine::load(&root, None, Some(1), None, &mut |_| {}).unwrap();
    assert_eq!(loaded.files_indexed.len(), 3);
    let mut paths: Vec<_> = (0..64).map(|i| root.join(format!("missing{i}"))).collect();
    paths.extend([
        root.join("lib"),
        root.join("app"),
        root.join("lib/q/B.java"),
        root.join("app/."),
    ]);
    PATH_TARGET_LOOKUPS.with(|count| count.set(0));
    let selected = path_targets(
        &loaded.db,
        &loaded.vfs,
        &loaded.working_set,
        &loaded.files_indexed,
        vlied_engine::installed_diagnostics_config(&loaded.db),
        &paths,
    );
    let expected: Vec<_> = loaded
        .files_indexed
        .iter()
        .copied()
        .filter(|&id| {
            let path = loaded.vfs.file_path(id);
            path.ends_with("A.java") || path.ends_with("B.java")
        })
        .collect();
    assert_eq!(selected, expected);
    let depth: usize = loaded
        .files_indexed
        .iter()
        .map(|&id| loaded.vfs.file_path(id).ancestors().count())
        .sum();
    assert!(PATH_TARGET_LOOKUPS.with(std::cell::Cell::get) <= depth);
}
