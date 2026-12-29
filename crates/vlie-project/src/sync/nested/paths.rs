// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The paths and module ids of a nested build as the build that includes it
//! spells them, and the check that the outermost model holds nothing outside
//! its root.

use std::path::{Path, PathBuf};

use rustc_hash::FxHashSet;

use super::super::build_inputs::resolved;
use super::super::config::{ClasspathItem, ProjectConfig};

/// `path` with `.` and `..` segments resolved lexically. A `..` that climbs
/// above the path's start stays, for the build that includes this one to
/// resolve.
pub(super) fn normalize_rel_path(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|p| *p != "..") {
                    parts.pop();
                } else {
                    parts.push("..");
                }
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// Resolves `..` and `.` segments of a `:`-separated module id, as
/// [`normalize_rel_path`] does those of a path.
fn normalize_module_id(id: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for seg in id.split(':').filter(|s| !s.is_empty() && *s != ".") {
        if seg == ".." && parts.last().is_some_and(|p| *p != "..") {
            parts.pop();
        } else {
            parts.push(seg);
        }
    }
    format!(":{}", parts.join(":"))
}

fn id_escapes_root(id: &str) -> bool {
    id.split(':').any(|seg| seg == "..")
}

/// Whether the normalized `path` is `dir` or lies under it.
pub(super) fn path_is_within(path: &str, dir: &str) -> bool {
    path == dir
        || path
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// The directory a nested build sits in, below the build that includes it.
pub(super) struct Mount {
    dir: String,
    id_prefix: String,
}

impl Mount {
    /// A build in `rel`, relative to the outer build's root.
    pub(super) fn at(rel: &str) -> Self {
        let dir = normalize_rel_path(rel);
        let id_prefix = format!(":{}", dir.replace('/', ":"));
        Self { dir, id_prefix }
    }

    /// The nested build's directory, relative to the outer build's root.
    pub(super) fn dir(&self) -> &str {
        &self.dir
    }

    /// The id the nested build's module `id` has in the outer model.
    pub(super) fn module_id(&self, id: &str) -> String {
        let prefix = &self.id_prefix;
        let joined = match id {
            ":" | ":root" | "" => prefix.clone(),
            id if id.starts_with(':') => format!("{prefix}{id}"),
            id => format!("{prefix}:{id}"),
        };
        normalize_module_id(&joined)
    }

    /// A path of the nested build, relative to the outer build's root. An
    /// absolute one is every build's already.
    pub(super) fn path(&self, path: &str) -> String {
        if Path::new(path).is_absolute() {
            return path.to_string();
        }
        if path.is_empty() || path == "." {
            return self.dir.clone();
        }
        normalize_rel_path(&format!("{}/{path}", self.dir))
    }
}

/// A build's root directory, as given and with its links resolved.
pub(super) struct BuildRoot<'a> {
    given: &'a Path,
    canonical: PathBuf,
}

impl<'a> BuildRoot<'a> {
    pub(super) fn of(root: &'a Path) -> Self {
        Self {
            given: root,
            canonical: resolved(root),
        }
    }

    /// `path`, relative to this root where it lies under it. A Maven model
    /// spells its source roots absolute and a Gradle one relative, so only
    /// this spelling compares. An absolute path outside the root stays
    /// absolute, so it never equals a path inside.
    pub(super) fn relative(&self, path: &str) -> String {
        let given = Path::new(path);
        if !given.is_absolute() {
            return normalize_rel_path(&path.replace('\\', "/"));
        }
        let stripped = crate::trust::strip_verbatim_prefix(given);
        let under = stripped
            .strip_prefix(&self.canonical)
            .or_else(|_| stripped.strip_prefix(self.given))
            .map(Path::to_path_buf)
            .or_else(|_| {
                resolved(&stripped)
                    .strip_prefix(&self.canonical)
                    .map(Path::to_path_buf)
            });
        match under {
            Ok(under) => normalize_rel_path(&under.to_string_lossy().replace('\\', "/")),
            Err(_) => {
                let outside = path.replace('\\', "/");
                let normalized = normalize_rel_path(&outside);
                if outside.starts_with('/') {
                    format!("/{normalized}")
                } else {
                    normalized
                }
            }
        }
    }

    /// Whether `path` leaves this root, through `..` or by being absolute
    /// and elsewhere.
    fn is_left_by(&self, path: &str) -> bool {
        let climbs = |path: &str| path.split(['/', '\\']).any(|seg| seg == "..");
        if Path::new(path).is_absolute() {
            let relative = self.relative(path);
            Path::new(&relative).is_absolute() || climbs(&relative)
        } else {
            climbs(path)
        }
    }
}

/// Drops what the outermost build's model holds outside `root`, its root: a
/// build a nested build includes through `..` resolves against each including
/// build's directory as it is merged outward, so only the model of the
/// outermost build can say a path or module id leaves the project. A build
/// also compiles directories by absolute paths, which leave it as well.
/// Returns one warning for each module, source root, or dependency dropped,
/// naming the module and path. A failed build stays, wherever it is: its
/// entry is the model's record of what didn't sync (REQ-7067), and nothing
/// reads files through it.
pub(in crate::sync) fn confine_to_root(model: &mut ProjectConfig, root: &Path) -> Vec<String> {
    let root = BuildRoot::of(root);
    let mut warnings: Vec<String> = Vec::new();
    // A module names each root itself and in a compilation, and is told of
    // it once.
    let mut warn = |warning: String| {
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    };
    let mut dropped: FxHashSet<String> = FxHashSet::default();
    model.modules.retain(|module| {
        let path = module.path.as_deref().unwrap_or("");
        let keep = !id_escapes_root(&module.id) && !root.is_left_by(path);
        if !keep {
            warn(format!(
                "Warning: dropping module {} ({path}), which is outside the project root",
                module.id
            ));
            dropped.insert(module.id.clone());
        }
        keep
    });
    let gone = |id: &str| id_escapes_root(id) || dropped.contains(id);
    for module in &mut model.modules {
        let id = module.id.clone();
        let mut keeps_root = |path: &str| {
            let keep = !root.is_left_by(path);
            if !keep {
                warn(format!(
                    "Warning: dropping source root {path} of module {id}, which is outside the \
                     project root"
                ));
            }
            keep
        };
        module.source_roots.retain(|sr| keeps_root(&sr.path));
        for compilation in &mut module.compilations {
            compilation.source_roots.retain(|path| keeps_root(path));
        }
        module.module_deps.retain(|dep| {
            let keep = !gone(&dep.id);
            if !keep {
                warn(format!(
                    "Warning: dropping the dependency of module {id} on {}, which is outside the \
                     project root",
                    dep.id
                ));
            }
            keep
        });
        let keeps_item = |item: &ClasspathItem| match item {
            ClasspathItem::Archive { .. } => true,
            ClasspathItem::Compilation { module, .. } => !gone(module),
        };
        module.exported_classpath.retain(keeps_item);
        for compilation in &mut module.compilations {
            compilation.classpath.retain(keeps_item);
            compilation
                .friend_module_compilations
                .retain(|friend| !gone(&friend.module));
        }
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_outside_the_root_never_reads_as_one_inside() {
        let root = BuildRoot::of(Path::new("/r"));
        assert_eq!(root.relative("/r/ext/src"), "ext/src");
        assert_eq!(root.relative("ext/./src/"), "ext/src");
        assert_eq!(root.relative("/ext/src"), "/ext/src");
        assert!(root.is_left_by("/ext/src"));
        assert!(root.is_left_by("/r/../ext/src"));
        assert!(root.is_left_by("../ext/src"));
        assert!(!root.is_left_by("/r/ext/src"));
        assert!(!root.is_left_by(""));
    }

    #[test]
    fn a_mount_spells_paths_and_ids_from_the_outer_root() {
        let mount = Mount::at("a/../tools/x");
        assert_eq!(mount.dir(), "tools/x");
        assert_eq!(mount.path(""), "tools/x");
        assert_eq!(mount.path("../y/src"), "tools/y/src");
        assert_eq!(mount.path("/abs/src"), "/abs/src");
        assert_eq!(mount.module_id(":root"), ":tools:x");
        assert_eq!(mount.module_id("lib"), ":tools:x:lib");
        assert_eq!(mount.module_id(":..:y"), ":tools:y");
    }
}
