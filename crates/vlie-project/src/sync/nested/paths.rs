// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The paths and module ids of a nested build as the build that includes it
//! spells them, and the check that the outermost model holds nothing outside
//! its root.

use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_common::{Backslash, RootSpelling};

use super::super::build_inputs::resolved;
use super::super::config::{ClasspathItem, ModuleConfig, ProjectConfig};

/// The drive a Windows path starts with, such as `C:`, or nothing.
fn drive_of(path: &str) -> &str {
    match path.as_bytes() {
        [letter, b':', ..] if letter.is_ascii_alphabetic() => &path[..2],
        _ => "",
    }
}

/// Whether `path` starts at a root or a drive, so it means the same in every
/// build. [`Path::is_absolute`] takes neither `/shared` on Windows nor
/// `C:/shared` elsewhere for one, and a model holds both wherever it is read.
fn is_rooted(path: &str) -> bool {
    path.starts_with(['/', '\\']) || !drive_of(path).is_empty()
}

/// The rooted `path` with `/` for each separator and with `.` and `..`
/// resolved lexically. A `..` at the root stays there.
fn normalize_rooted(path: &str) -> String {
    let drive = drive_of(path);
    let rest = &path[drive.len()..];
    let root = if rest.starts_with(r"\\") {
        "//"
    } else if rest.starts_with(['/', '\\']) {
        "/"
    } else {
        ""
    };
    let normalized = normalize_rel_path(rest);
    let below = normalized
        .split('/')
        .skip_while(|segment| *segment == "..")
        .collect::<Vec<_>>()
        .join("/");
    format!("{drive}{root}{below}")
}

/// `path` with `.` and `..` segments resolved lexically and `/` for each
/// separator. A `..` that climbs above the path's start stays, for the build
/// that includes this one to resolve.
pub(super) fn normalize_rel_path(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for seg in path.split(['/', '\\']) {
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
        if is_rooted(path) {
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

/// What is left of the normalized `path` below the directory `root`.
fn below(path: &str, root: &Path) -> Option<String> {
    let root = root.to_str().filter(|root| is_rooted(root))?;
    let rest = RootSpelling::of(root)?.strip(path, Backslash::Plain)?;
    (rest.is_empty() || rest.starts_with('/')).then(|| rest.trim_start_matches('/').to_string())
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
        if !is_rooted(path) {
            return normalize_rel_path(path);
        }
        let given = crate::trust::strip_verbatim_prefix(Path::new(path));
        let spelled = normalize_rooted(&given.to_string_lossy());
        below(&spelled, &self.canonical)
            .or_else(|| below(&spelled, self.given))
            .or_else(|| {
                let linked = normalize_rooted(&resolved(&given).to_string_lossy());
                below(&linked, &self.canonical)
            })
            .unwrap_or(spelled)
    }

    /// The directory the model's `path` names.
    pub(super) fn directory(&self, path: &str) -> PathBuf {
        let relative = self.relative(path);
        if is_rooted(&relative) {
            PathBuf::from(relative)
        } else if relative.is_empty() {
            self.canonical.clone()
        } else {
            self.canonical.join(relative)
        }
    }

    /// Whether `path` leaves this root, through `..` or by starting at a root
    /// of its own elsewhere.
    fn is_left_by(&self, path: &str) -> bool {
        if is_rooted(path) {
            is_rooted(&self.relative(path))
        } else {
            path.split(['/', '\\']).any(|segment| segment == "..")
        }
    }
}

/// Drops what the outermost build's model holds outside `root`, its root: a
/// build a nested build includes through `..` resolves against each including
/// build's directory as it is merged outward, so only the model of the
/// outermost build can say a path or module id leaves the project. A build
/// also compiles directories by absolute paths, which leave it as well.
/// A classpath reference to a module the complete model doesn't hold goes
/// too, as one to a module that a nested build of another shape replaced
/// does. Returns one warning for each module, source root, or dependency
/// dropped, naming the module and path. A failed build stays, wherever it
/// is: its entry is the model's record of what didn't sync (REQ-7067), and
/// nothing reads files through it.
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
    }
    drop_unsupplied(model, gone, warn);
    warnings
}

/// Drop each classpath reference to a module the complete `model` doesn't
/// hold, and mark the classpath it leaves incomplete, and each friend that
/// is no compilation. A module of the model needn't list a compilation that a
/// classpath names: a build puts the output of one that holds resources alone
/// there too. `gone` says which modules `warn` has told of already.
fn drop_unsupplied(
    model: &mut ProjectConfig,
    gone: impl Fn(&str) -> bool,
    mut warn: impl FnMut(String),
) {
    let held = compilations_of(model);
    retain_outputs(model, |user, producer, compilation| {
        let keep = held.contains_key(producer);
        if !keep && !gone(producer) {
            warn(unsupplied(user, producer, compilation));
        }
        keep
    });
    let compilations = model.modules.iter_mut().flat_map(|m| &mut m.compilations);
    for compilation in compilations {
        compilation.friend_module_compilations.retain(|friend| {
            held.get(&friend.module)
                .is_some_and(|names| names.contains(&friend.compilation))
        });
    }
}

/// The warning for the output of `compilation` of `producer`, which the
/// classpath of the module `user` loses.
pub(super) fn unsupplied(user: &str, producer: &str, compilation: &str) -> String {
    format!(
        "Warning: dropping {compilation} of {producer} from the classpath of module {user}, \
         because no build supplies it"
    )
}

/// Keep the compilations on each classpath of `model` for which `keep`
/// holds, given the module that reads one, the module it is of and its name.
/// A classpath that loses one is incomplete.
pub(super) fn retain_outputs(
    model: &mut ProjectConfig,
    mut keep: impl FnMut(&str, &str, &str) -> bool,
) {
    for module in &mut model.modules {
        let user = module.id.as_str();
        let mut prune = |classpath: &mut Vec<ClasspathItem>, incomplete: &mut bool| {
            let before = classpath.len();
            classpath.retain(|item| match item {
                ClasspathItem::Archive { .. } => true,
                ClasspathItem::Compilation {
                    module,
                    compilation,
                } => keep(user, module, compilation),
            });
            *incomplete |= classpath.len() < before;
        };
        prune(
            &mut module.exported_classpath,
            &mut module.exported_classpath_incomplete,
        );
        for compilation in &mut module.compilations {
            prune(
                &mut compilation.classpath,
                &mut compilation.classpath_incomplete,
            );
        }
    }
}

/// The names of the compilations each module of `model` has, derived ones
/// included.
pub(super) fn compilations_of(model: &ProjectConfig) -> FxHashMap<String, FxHashSet<String>> {
    let names = |module: &ModuleConfig| match module.compilations.as_slice() {
        [] => module
            .effective_compilations()
            .into_iter()
            .map(|c| c.name)
            .collect(),
        listed => listed.iter().map(|c| c.name.clone()).collect(),
    };
    let modules = model.modules.iter();
    modules
        .map(|module| (module.id.clone(), names(module)))
        .collect()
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

    /// A model names paths as the system it was written on does, and each
    /// spelling is taken for what it is on every system.
    #[test]
    fn a_windows_path_is_rooted_and_rebased_like_any_other() {
        let rooted = [
            "/shared",
            r"\shared",
            r"C:\shared",
            "c:/shared",
            r"\\host\share",
        ];
        for rooted in rooted {
            assert!(is_rooted(rooted), "{rooted}");
            assert_eq!(Mount::at("a").path(rooted), rooted);
        }
        for relative in ["shared", "../shared", r"..\shared", "", "."] {
            assert!(!is_rooted(relative), "{relative}");
        }
        assert_eq!(normalize_rel_path(r"..\core\.\src"), "../core/src");
        assert_eq!(Mount::at("a").path(r"..\core\src"), "core/src");
        assert_eq!(normalize_rooted(r"C:\..\shared\x\..\src"), "C:/shared/src");
        assert_eq!(normalize_rooted("/../shared"), "/shared");
        assert_eq!(normalize_rooted(r"\\host\share\src"), "//host/share/src");
    }

    #[test]
    fn a_windows_root_holds_what_lies_under_it_in_any_spelling() {
        let root = BuildRoot::of(Path::new(r"C:\r"));
        let inside = [
            r"C:\r\ext\src",
            "c:/R/ext/src",
            r"\\?\C:\r\ext\src",
            r"C:\r\x\..\ext\src",
        ];
        for inside in inside {
            assert_eq!(root.relative(inside), "ext/src", "{inside}");
            assert!(!root.is_left_by(inside), "{inside}");
        }
        let outside = [
            r"C:\ext\src",
            r"C:\rest\src",
            r"C:\r\..\src",
            r"D:\r\src",
            "/r/src",
            r"..\src",
        ];
        for outside in outside {
            assert!(root.is_left_by(outside), "{outside}");
        }
        assert_eq!(root.relative(r"C:\..\shared"), "C:/shared");
    }
}
