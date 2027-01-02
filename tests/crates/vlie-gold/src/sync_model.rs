// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Strict build-sync model golds. The temporary workspace's absolute path
//! is replaced by a stable marker in paths within that workspace.

use std::{fmt::Write as _, fs, path::Path};

use serde_json::Value;

/// Render and compare the fixture's source and report files, in path
/// order, followed by its complete extracted sync model. Absolute paths
/// under `root` use `{{workspace}}` and slash separators so a temporary
/// checkout name and host path separator do not affect the gold.
pub fn assert_model(path: &Path, model: Value, root: &Path) {
    let mut model = model;
    normalize_paths(&mut model, root);
    let rendered = serde_json::to_string_pretty(&model).expect("serialize sync model gold");
    let sources = render_sources(path);
    crate::layer::assert_sidecar(path, &format!("{sources}## Model\n{rendered}\n"));
}

fn normalize_paths(model: &mut Value, root: &Path) {
    let root = root.to_string_lossy();
    let mut pending = vec![model];
    while let Some(value) = pending.pop() {
        match value {
            Value::String(text) => {
                if let Some(suffix) = text.strip_prefix(root.as_ref())
                    && (suffix.is_empty() || suffix.starts_with(['/', '\\']))
                {
                    *text = format!("{{{{workspace}}}}{}", suffix.replace('\\', "/"));
                }
            }
            Value::Array(values) => pending.extend(values),
            Value::Object(values) => pending.extend(values.values_mut()),
            _ => {}
        }
    }
}

fn render_sources(sidecar: &Path) -> String {
    let fixture = sidecar.parent().expect("sync model fixture directory");
    let mut pending = vec![fixture.to_path_buf()];
    let mut files = Vec::new();
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory).expect("read sync model fixture directory") {
            let entry = entry.expect("read sync model fixture entry");
            let path = entry.path();
            if path == sidecar {
                continue;
            }
            let kind = entry.file_type().expect("sync model fixture entry type");
            if kind.is_dir() {
                pending.push(path);
            } else {
                assert!(
                    kind.is_file(),
                    "non-file sync model fixture input: {path:?}"
                );
                let relative = path
                    .strip_prefix(fixture)
                    .expect("fixture-relative path")
                    .to_str()
                    .expect("UTF-8 fixture path")
                    .replace(std::path::MAIN_SEPARATOR, "/");
                files.push((relative, path));
            }
        }
    }
    files.sort_by(|left, right| left.0.cmp(&right.0));
    assert!(
        !files.is_empty(),
        "sync model fixture {fixture:?} has no inputs"
    );
    let mut rendered = String::from("## Source\n");
    for (relative, path) in files {
        let contents =
            fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {path:?}: {error}"));
        writeln!(rendered, "### {relative}").expect("write source heading");
        rendered.push_str(&contents);
        if !contents.ends_with('\n') {
            rendered.push('\n');
        }
        rendered.push('\n');
    }
    rendered
}
