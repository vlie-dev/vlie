// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-file extension configuration, extension metadata queries, and written
//! name resolution shared with body-stage facts.

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_extension_abi::{self as api, LocalKind};
use vlie_salsa::{Db, ExtensionConfigFile, SourceFile};

use crate::api_model::FileContext;
use vlie_declaration_index::decl_queries::ClassViewKey;
use vlie_item_tree::item_tree::ItemTree;
use vlie_item_tree::queries::item_tree;

use super::host::{enabled_extensions, loaded_extension};

/// The configuration files on `file`'s directory path up to the project
/// root, nearest first, with the name each has (ADR-0687, REQ-1484). The
/// value is compared, so an edit to one file reruns only the files whose
/// list it changes.
#[salsa::tracked(returns(ref))]
pub fn extension_config(db: &dyn Db, file: SourceFile) -> Box<[(SmolStr, api::ConfigFile)]> {
    let Some(input) = db.extension_config_files() else {
        return Box::default();
    };
    let root = input.root(db).as_str();
    let files = input.files(db);
    if files.is_empty() {
        return Box::default();
    }
    let imported = input.imported(db);
    let mut by_dir: FxHashMap<&str, Vec<&ExtensionConfigFile>> = FxHashMap::default();
    for config_file in files.iter() {
        let dir = config_file.dir.as_str().trim_end_matches('/');
        by_dir.entry(dir).or_default().push(config_file);
    }
    let mut by_path: Option<FxHashMap<SmolStr, &ExtensionConfigFile>> = None;
    let normalized_root = root.trim_end_matches('/');
    let path = file.path(db).as_str();
    let mut found = Vec::new();
    let mut dir = path.rsplit_once('/').map_or("", |(dir, _)| dir);
    loop {
        if !is_within(dir, root) {
            break;
        }
        let lookup_dir = dir.trim_end_matches('/');
        if let Some(dir_files) = by_dir.get(lookup_dir) {
            let relative = lookup_dir
                .strip_prefix(normalized_root)
                .unwrap_or(lookup_dir)
                .trim_start_matches('/');
            for f in dir_files {
                let mut imports = Vec::new();
                if !f.imports.is_empty() {
                    let by_path = by_path.get_or_insert_with(|| {
                        let mut map = FxHashMap::with_capacity_and_hasher(
                            files.len() + imported.len(),
                            Default::default(),
                        );
                        for config_file in files.iter().chain(imported.iter()) {
                            map.entry(config_file.path()).or_insert(config_file);
                        }
                        map
                    });
                    let mut visited = FxHashSet::default();
                    visited.insert(f.path());
                    flatten_imports(&f.imports, by_path, &mut visited, &mut imports);
                }
                found.push((
                    f.name.clone(),
                    api::ConfigFile {
                        dir: relative.into(),
                        text: f.text.clone(),
                        imports,
                    },
                ));
            }
        }
        if lookup_dir == normalized_root || lookup_dir.is_empty() {
            break;
        }
        dir = lookup_dir.rsplit_once('/').map_or("", |(parent, _)| parent);
    }
    found.into_boxed_slice()
}

/// The files `paths` name, each one's own imports before it, depth first in
/// the order written, a file already in `visited` left out so a cycle ends
/// (ADR-0688, REQ-1498).
fn flatten_imports(
    paths: &[SmolStr],
    by_path: &FxHashMap<SmolStr, &ExtensionConfigFile>,
    visited: &mut FxHashSet<SmolStr>,
    out: &mut Vec<api::ImportedConfig>,
) {
    struct Frame<'a> {
        imports: &'a [SmolStr],
        next: usize,
        emit: Option<(SmolStr, &'a ExtensionConfigFile)>,
    }

    let mut stack = vec![Frame {
        imports: paths,
        next: 0,
        emit: None,
    }];
    while let Some(frame) = stack.last_mut() {
        if frame.next < frame.imports.len() {
            let path = &frame.imports[frame.next];
            frame.next += 1;
            if !visited.insert(path.clone()) {
                continue;
            }
            let Some(&file) = by_path.get(path) else {
                continue;
            };
            stack.push(Frame {
                imports: &file.imports,
                next: 0,
                emit: Some((path.clone(), file)),
            });
        } else {
            let finished = stack.pop().expect("invariant: stack is non-empty");
            if let Some((path, file)) = finished.emit {
                out.push(api::ImportedConfig {
                    path,
                    text: file.text.clone(),
                });
            }
        }
    }
}

/// Whether the directory `dir` is `root` or lies under it.
pub(super) fn is_within(dir: &str, root: &str) -> bool {
    if root.is_empty() {
        return true;
    }
    let trimmed_root = root.trim_end_matches('/');
    if trimmed_root.is_empty() {
        // `root` is the filesystem root (`"/"`). Root-level files split to
        // `dir == ""` via `rsplit_once('/')`, while nested directories start
        // with `'/'`.
        return dir.is_empty() || dir.starts_with('/');
    }
    let trimmed_dir = dir.trim_end_matches('/');
    trimmed_dir == trimmed_root
        || trimmed_dir
            .strip_prefix(trimmed_root)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// The types whose locals take their initializer's type in `file`, by
/// qualified name, from every extension that runs on it (ADR-0687,
/// REQ-1471).
#[salsa::tracked(returns(ref))]
pub fn extension_local_types(db: &dyn Db, file: SourceFile) -> Box<[(SmolStr, LocalKind)]> {
    enabled_extensions(db, file)
        .iter()
        .filter_map(|id| loaded_extension(db, vlie_salsa::Name::new(db, id.clone())).as_ref())
        .flat_map(|e| e.local_types.iter().cloned())
        .collect()
}

/// The annotations that make a local class of `file` a helper, by
/// qualified name, from every extension that runs on it (ADR-0688,
/// REQ-1494).
#[salsa::tracked(returns(ref))]
pub fn extension_helpers(db: &dyn Db, file: SourceFile) -> Box<[SmolStr]> {
    enabled_extensions(db, file)
        .iter()
        .filter_map(|id| loaded_extension(db, vlie_salsa::Name::new(db, id.clone())).as_ref())
        .flat_map(|e| e.helpers.iter().cloned())
        .collect()
}

/// The annotations that exempt the body of a method of an anonymous or
/// local class of `file` from reporting checked exceptions, by qualified
/// name, from every extension that runs on it: the methods no plugin reads,
/// whose exemption no `sneaky_throws` fact can state (ADR-0687, REQ-1472).
#[salsa::tracked(returns(ref))]
pub fn extension_sneaky_throws_annotations(db: &dyn Db, file: SourceFile) -> Box<[SmolStr]> {
    enabled_extensions(db, file)
        .iter()
        .filter_map(|id| loaded_extension(db, vlie_salsa::Name::new(db, id.clone())).as_ref())
        .flat_map(|e| e.sneaky_throws_annotations.iter().cloned())
        .collect()
}

/// The elements of a plugin's own annotations, by qualified annotation
/// name, that the processor takes out before javac reads the annotation, so
/// no element check reports them, from every extension that runs on `file`
/// (ADR-0688).
#[salsa::tracked(returns(ref))]
pub fn extension_stripped_elements(db: &dyn Db, file: SourceFile) -> Box<[(SmolStr, SmolStr)]> {
    enabled_extensions(db, file)
        .iter()
        .filter_map(|id| loaded_extension(db, vlie_salsa::Name::new(db, id.clone())).as_ref())
        .flat_map(|e| {
            e.annotations.iter().flat_map(move |a| {
                e.stripped_elements
                    .iter()
                    .map(move |el| (a.clone(), el.clone()))
            })
        })
        .collect()
}

/// What a plugin's view of the classes in `tree`, a workspace file's, needs
/// from the file, its configuration files included.
pub(super) fn file_context<'a>(
    db: &'a dyn Db,
    file: SourceFile,
    tree: &'a ItemTree,
) -> FileContext<'a> {
    let view = ClassViewKey::of_file(db, file.file_id(db));
    FileContext::of_tree(db, view, file.language(db), tree)
}

/// What a name written in one file, an annotation's or a local's type,
/// means by the file's declarations and imports: the rule a plugin's view
/// of an annotation follows, which the body facts read so they and the
/// plugin agree (ADR-0688).
pub struct WrittenNames<'a>(FileContext<'a>);

impl<'a> WrittenNames<'a> {
    /// The names of `file`.
    pub fn new(db: &'a dyn Db, file: SourceFile) -> Self {
        WrittenNames(file_context(db, file, item_tree(db, file)))
    }

    /// The qualified name `written`, dot-separated segments, means, or
    /// `None` when nothing names it.
    pub fn meaning(&self, written: &[&str]) -> Option<SmolStr> {
        self.0.qualify(written)
    }
}
