// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Select earlier source copies while preserving compilation visibility.

use super::*;

/// Whether `from` reaches `target` in the compilation dependency graph.
fn compilation_reaches(
    edges: &BTreeMap<vlie_salsa::CompilationId, Vec<vlie_salsa::CompilationId>>,
    from: &vlie_salsa::CompilationId,
    target: &vlie_salsa::CompilationId,
) -> bool {
    let mut stack = vec![from];
    let mut visited: FxHashSet<&vlie_salsa::CompilationId> = FxHashSet::default();
    while let Some(current) = stack.pop() {
        if current == target {
            return true;
        }
        if visited.insert(current) {
            stack.extend(edges.get(current).into_iter().flatten());
        }
    }
    false
}

/// Whether `current` may analyze `keeper`'s byte-identical copy of a file in
/// place of its own: either has no compilation (catch-all or unstated edges),
/// or `current` reaches `keeper` through compilation-scoped edges AND every
/// compilation depending on `current` also reaches `keeper` (so dropping
/// `current`'s copy never hides the type from its downstream dependents).
pub(super) fn shares_copy(
    stated: &BTreeMap<vlie_salsa::CompilationId, Vec<vlie_salsa::CompilationId>>,
    current: &Option<vlie_salsa::CompilationId>,
    keeper: Option<&vlie_salsa::CompilationId>,
) -> bool {
    let (Some(current), Some(keeper)) = (current, keeper) else {
        return true;
    };
    if current == keeper || !stated.contains_key(current) {
        return true;
    }
    if !compilation_reaches(stated, current, keeper) {
        return false;
    }
    // Every direct dependent of `current` must also directly list `keeper` on
    // its own compilation classpath (`ModuleVisibility` is 1-hop direct per
    // ADR-0387); otherwise dropping `current`'s copy hides types `current`
    // compiles from modules that depend only on `current`.
    for (dependent, deps) in stated {
        if dependent != current && deps.contains(current) && !deps.contains(keeper) {
            return false;
        }
    }
    true
}

/// The first file discovery found with some content, which it keeps, and
/// the compilation that compiles it.
#[derive(Clone)]
pub(super) struct CopyKeeper {
    /// Physical path of the retained source.
    pub(super) path: PathBuf,
    /// Compilation that owns the retained source, when known.
    pub(super) compilation: Option<vlie_salsa::CompilationId>,
}

/// The file that kept an earlier copy of `path` that decodes to the same text, or `None`
/// when `path` is the first file with its content, which `compilation` now
/// keeps.
pub(super) fn earlier_copy_owner(
    fingerprint: &crate::layout::SourceFingerprint,
    path: &Path,
    placement: Option<&vlie_project_model::JavaModulePlacement>,
    seen: &mut FxHashMap<u64, CopyKeeper>,
    compilation: &Option<vlie_salsa::CompilationId>,
) -> Option<CopyKeeper> {
    use std::collections::hash_map::Entry;
    use std::hash::{Hash, Hasher};
    let crate::layout::SourceFingerprint::Loaded { hash, undecodable } = fingerprint else {
        return None;
    };
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    hash.hash(&mut hasher);
    // Different undecodable bytes decode to the same replacement text.
    undecodable.hash(&mut hasher);
    if path.file_name().is_some_and(|n| n == "module-info.java") {
        path.parent().hash(&mut hasher);
    }
    match placement {
        Some(vlie_project_model::JavaModulePlacement::SourcePath { name }) => {
            ("source-path", name).hash(&mut hasher);
        }
        Some(vlie_project_model::JavaModulePlacement::Patch { name }) => {
            ("patch", name).hash(&mut hasher);
        }
        None => {}
    }
    match seen.entry(hasher.finish()) {
        Entry::Occupied(keeper) => Some(keeper.get().clone()),
        Entry::Vacant(slot) => {
            slot.insert(CopyKeeper {
                path: path.to_path_buf(),
                compilation: compilation.clone(),
            });
            None
        }
    }
}

#[cfg(test)]
mod tests;
