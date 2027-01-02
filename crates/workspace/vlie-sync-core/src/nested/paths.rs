// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The paths and module ids of a nested build as the build that includes it
//! spells them, and the check that the outermost model holds nothing outside
//! its root.

use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::{Backslash, RootSpelling};

use super::super::config::{ClasspathItem, ModuleConfig, ProjectConfig};
use vlie_sync_inputs::hashes::{BuildDiscoverySource, DiskBuildDiscoverySource};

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
/// Recognize Unix and Windows rooted path spellings.
pub fn is_rooted(path: &str) -> bool {
    path.starts_with(['/', '\\']) || !drive_of(path).is_empty()
}

/// The rooted `path` with `/` for each separator and with `.` and `..`
/// resolved lexically. A `..` at the root stays there.
/// Normalize components of an absolute path.
pub fn normalize_rooted(path: &str) -> String {
    let unprefixed = path
        .starts_with(r"\\?\")
        .then(|| vlie_project_model::trust::paths::strip_windows_verbatim_str(path));
    let path = unprefixed.as_deref().unwrap_or(path);
    let drive = drive_of(path);
    let rest = &path[drive.len()..];
    let mut components = rest.split(['/', '\\']).filter(|seg| !seg.is_empty());
    if drive.is_empty()
        && RootSpelling::of(rest).is_some_and(|root| root.is_windows())
        && let (Some(server), Some(share)) = (components.next(), components.next())
    {
        let below = normalize_segments(components, false).join("/");
        return if below.is_empty() {
            format!("//{server}/{share}")
        } else {
            format!("//{server}/{share}/{below}")
        };
    }
    let root = if rest.starts_with(['/', '\\']) {
        "/"
    } else {
        ""
    };
    let below = normalize_segments(rest.split(['/', '\\']), false).join("/");
    format!("{drive}{root}{below}")
}

/// `path` with `.` and `..` segments resolved lexically and `/` for each
/// separator. A `..` that climbs above the path's start stays, for the build
/// that includes this one to resolve.
pub fn normalize_rel_path(path: &str) -> String {
    normalize_segments(path.split(['/', '\\']), true).join("/")
}

fn normalize_segments<'a>(
    segments: impl Iterator<Item = &'a str>,
    retain_parents: bool,
) -> Vec<&'a str> {
    let mut parts = Vec::new();
    for seg in segments {
        match seg {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|p| *p != "..") {
                    parts.pop();
                } else if retain_parents {
                    parts.push("..");
                }
            }
            other => parts.push(other),
        }
    }
    parts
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
pub fn path_is_within(path: &str, dir: &str) -> bool {
    path == dir
        || path
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// The directory a nested build sits in, below the build that includes it.
pub struct Mount {
    dir: String,
    id_prefix: String,
}

impl Mount {
    /// A build in `rel`, relative to the outer build's root or absolute
    /// when the roots do not share an ancestor.
    pub fn at(rel: &str) -> Self {
        let dir = if is_rooted(rel) {
            normalize_rooted(rel)
        } else {
            normalize_rel_path(rel)
        };
        let id_prefix = format!(":{}", dir.replace('/', ":"));
        Self { dir, id_prefix }
    }

    /// The nested build's relative or absolute directory.
    pub fn dir(&self) -> &str {
        &self.dir
    }

    /// The id the nested build's module `id` has in the outer model.
    pub fn module_id(&self, id: &str) -> String {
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
    pub fn path(&self, path: &str) -> String {
        if is_rooted(path) {
            return path.to_string();
        }
        if path.is_empty() || path == "." {
            return self.dir.clone();
        }
        let joined = format!("{}/{path}", self.dir);
        if is_rooted(&self.dir) {
            normalize_rooted(&joined)
        } else {
            normalize_rel_path(&joined)
        }
    }
}

/// Express a canonical build directory relative to the canonical including
/// root, retaining parent segments. A path on another drive or share has
/// no common rooted ancestor and keeps its absolute spelling.
pub(super) fn build_mount_path(root: &Path, dir: &Path) -> String {
    for (ascents, ancestor) in root.ancestors().enumerate() {
        if !ancestor.has_root() {
            break;
        }
        if let Ok(rest) = dir.strip_prefix(ancestor) {
            let mut relative = PathBuf::new();
            relative.extend(std::iter::repeat_n("..", ascents));
            relative.push(rest);
            return relative.to_string_lossy().replace('\\', "/");
        }
    }
    dir.to_string_lossy().replace('\\', "/")
}

/// A build's root directory, as given and with its links resolved.
pub struct BuildRoot<'a> {
    source: &'a dyn BuildDiscoverySource,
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
    pub fn of(root: &'a Path) -> Self {
        Self::of_from(root, &DiskBuildDiscoverySource)
    }

    /// Resolve model paths using the supplied filesystem observations.
    pub(crate) fn of_from(root: &'a Path, source: &'a dyn BuildDiscoverySource) -> Self {
        Self {
            source,
            given: root,
            canonical: source.resolved(root),
        }
    }

    /// `path`, relative to this root where it lies under it. A Maven model
    /// spells its source roots absolute and a Gradle one relative, so only
    /// this spelling compares. An absolute path outside the root stays
    /// absolute, so it never equals a path inside.
    pub fn relative(&self, path: &str) -> String {
        if !is_rooted(path) {
            return normalize_rel_path(path);
        }
        let given = vlie_project_model::trust::strip_verbatim_prefix(Path::new(path));
        let spelled = normalize_rooted(&given.to_string_lossy());
        below(&spelled, &self.canonical)
            .or_else(|| below(&spelled, self.given))
            .or_else(|| {
                let linked = normalize_rooted(&self.source.resolved(&given).to_string_lossy());
                below(&linked, &self.canonical)
            })
            .unwrap_or(spelled)
    }

    /// The directory spelling the model's `path` names. Preserve parent
    /// segments so the filesystem resolves a link before following `..`.
    pub fn directory(&self, path: &str) -> PathBuf {
        let spelling =
            vlie_project_model::trust::paths::strip_windows_verbatim_str(path).replace('\\', "/");
        if is_rooted(&spelling) {
            PathBuf::from(spelling)
        } else {
            self.canonical.join(spelling)
        }
    }

    /// Whether `path` leaves this root, through `..` or by starting at a root
    /// of its own elsewhere.
    /// Whether a path leaves this build root.
    pub fn is_left_by(&self, path: &str) -> bool {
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
pub fn confine_to_root(model: &mut ProjectConfig, root: &Path) -> Vec<String> {
    confine_to_root_from(&DiskBuildDiscoverySource, model, root)
}

/// Confine the model using the supplied path observations.
pub fn confine_to_root_from(
    source: &dyn BuildDiscoverySource,
    model: &mut ProjectConfig,
    root: &Path,
) -> Vec<String> {
    let root = BuildRoot::of_from(root, source);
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
pub fn unsupplied(user: &str, producer: &str, compilation: &str) -> String {
    format!(
        "Warning: dropping {compilation} of {producer} from the classpath of module {user}, \
         because no build supplies it"
    )
}

/// Keep the compilations on each classpath of `model` for which `keep`
/// holds, given the module that reads one, the module it is of and its name.
/// A classpath that loses one is incomplete.
pub fn retain_outputs(model: &mut ProjectConfig, mut keep: impl FnMut(&str, &str, &str) -> bool) {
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
pub fn compilations_of(model: &ProjectConfig) -> FxHashMap<String, FxHashSet<String>> {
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
