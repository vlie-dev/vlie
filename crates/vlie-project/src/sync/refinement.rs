// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Validate compilation references before any path or graph is used.

use rustc_hash::{FxHashMap, FxHashSet};

use super::config::{ClasspathItem, ProjectConfig};

pub(super) fn validate(model: &ProjectConfig) -> Result<(), &'static str> {
    let mut modules = FxHashSet::default();
    let valid_path = |path: &str| !path.is_empty() && !path.contains('\0');
    let source_path = |path: &str| {
        valid_path(path)
            && !path.starts_with(['/', '\\'])
            && path.as_bytes().get(1) != Some(&b':')
            && !path.split(['/', '\\']).any(|part| part == "..")
    };
    if model.jar_pool.iter().any(|entry| !valid_path(&entry.path)) {
        return Err("invalid archive path");
    }
    for module in &model.modules {
        if module.id.is_empty() || !modules.insert(&module.id) {
            return Err("empty or duplicate module id");
        }
        if module.source_roots.iter().any(|r| !source_path(&r.path))
            || module
                .dependency_refs
                .iter()
                .any(|r| r.index >= model.jar_pool.len())
        {
            return Err("invalid source path or archive reference");
        }
        let mut edges = FxHashMap::default();
        for c in &module.compilations {
            if c.name.is_empty() || edges.insert(&c.name, &c.kmp_depends_on).is_some() {
                return Err("empty or duplicate compilation name");
            }
            if c.source_roots.iter().any(|path| !source_path(path))
                || c.classpath.iter().any(|item| {
                    matches!(item,
                    ClasspathItem::Archive { index } if *index >= model.jar_pool.len())
                })
            {
                return Err("invalid compilation path or archive reference");
            }
            if c.kmp_variants.iter().flatten().any(|(library, variants)| {
                !library
                    .split_once(':')
                    .is_some_and(|(group, name)| !group.is_empty() && !name.is_empty())
                    || variants.iter().any(String::is_empty)
            }) {
                return Err("invalid Kotlin variant record");
            }
        }
        let mut done = FxHashSet::default();
        for c in &module.compilations {
            if c.friend_compilations
                .iter()
                .chain(&c.depends_on)
                .any(|id| id == &c.name || !edges.contains_key(id))
            {
                return Err("invalid compilation dependency");
            }
            let mut active = FxHashSet::default();
            let mut stack = vec![(&c.name, false)];
            while let Some((id, exit)) = stack.pop() {
                if exit {
                    active.remove(id);
                    done.insert(id);
                } else if !done.contains(id) {
                    if !active.insert(id) {
                        return Err("cyclic Kotlin source set refinement");
                    }
                    let parents = edges.get(id).ok_or("unknown Kotlin source set")?;
                    stack.push((id, true));
                    stack.extend(parents.iter().map(|name| (name, false)));
                }
            }
        }
    }
    Ok(())
}
