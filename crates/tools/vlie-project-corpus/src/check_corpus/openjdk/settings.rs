// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a tree's make files add to each module's compilation: the javac
//! options its build passes and the sources it leaves out.

use std::io::{ErrorKind, Write as _};
use std::path::Path;

use anyhow::{Context, Result, bail};

use super::{Os, Unit, make};

/// The make files, relative to the repository root, that hold the module
/// settings of a tree of feature version `feature`, as Git sparse-checkout
/// patterns. JDK 8 has no modules, and its few exclusions are written here.
pub(crate) fn make_files(feature: u8) -> Option<&'static str> {
    match feature {
        ..9 => None,
        9..17 => Some(SHARED_MAKE_FILE),
        _ => Some("make/modules/*/Java.gmk"),
    }
}

/// The one make file holding every module's settings up to JDK 16, each
/// variable prefixed with its module's name.
const SHARED_MAKE_FILE: &str = "make/CompileJavaModules.gmk";

/// What the tree's make files add to a module's compilation.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct BuildSettings {
    /// The javac options that change what the module's sources resolve to.
    pub(super) args: Vec<String>,
    /// Directories, relative to each root, that the build leaves out.
    excludes: Vec<String>,
    /// Files the build leaves out: each a path's ending, or a path under
    /// [`make::TOPDIR`].
    exclude_files: Vec<String>,
}

impl BuildSettings {
    /// The settings that `variables` holds under the names `prefix` starts,
    /// keeping the options that change resolution and ignoring the rest, such
    /// as warnings, `-Xlint` and doclint.
    fn new(module: &str, variables: &make::Variables, prefix: &str, flags: &str) -> Self {
        let words = |name: &str| -> Vec<String> {
            variables
                .get(&format!("{prefix}{name}"))
                .map(|value| {
                    make::words(value)
                        .into_iter()
                        .map(|w| w.trim_matches(['\'', '"']).to_string())
                        .collect()
                })
                .unwrap_or_default()
        };
        // A word holding what the reader can't expand names no file or module.
        let expanded = |word: &String| {
            let known = !word.replace(make::TOPDIR, "").contains('$');
            if !known {
                let _ = writeln!(
                    std::io::stdout(),
                    "{module}: skipping `{word}`, which only make can expand"
                );
            }
            known
        };
        let mut args = Vec::new();
        let mut options = words(flags).into_iter();
        while let Some(word) = options.next() {
            let (option, joined) = match word.split_once('=') {
                Some((option @ ("--add-exports" | "--add-reads"), value)) => {
                    (option, Some(value.to_string()))
                }
                _ => (word.as_str(), None),
            };
            match option {
                "--add-exports" | "--add-reads" => {
                    if let Some(value) = joined.or_else(|| options.next())
                        && expanded(&value)
                    {
                        args.extend([option.to_string(), value]);
                    }
                }
                "--enable-preview" => args.push(word),
                _ => {}
            }
        }
        let mut excludes = words("EXCLUDES");
        excludes.retain(expanded);
        let mut exclude_files = words("EXCLUDE_FILES");
        exclude_files.retain(expanded);
        Self {
            args,
            excludes,
            exclude_files,
        }
    }

    /// The source root patterns that leave out of `root`, a root of the tree
    /// at `tree`, what the build leaves out. make matches an excluded file as
    /// the ending of its path, and an excluded directory under each root.
    pub(super) fn root_excludes(&self, tree: &Path, root: &Path) -> Vec<String> {
        let directories = self.excludes.iter().map(|dir| format!("{dir}/**"));
        let files = self.exclude_files.iter().filter_map(|file| {
            let Some(in_tree) = file.strip_prefix(make::TOPDIR) else {
                return Some(format!("**/*{file}"));
            };
            let path = tree.join(in_tree.trim_start_matches('/'));
            let under = path.strip_prefix(root).ok()?;
            Some(under.to_string_lossy().into_owned())
        });
        let mut patterns: Vec<String> = Vec::new();
        // JDK 11 lists some files twice.
        for pattern in directories.chain(files) {
            if !patterns.contains(&pattern) {
                patterns.push(pattern);
            }
        }
        patterns
    }
}

/// Reads into each of `units` the settings the make files of the tree at
/// `tree` give its module in a build for `os`. A tree without them would be
/// modeled as compiling what its build doesn't, so it is an error.
pub(super) fn read_build_settings(
    units: &mut [Unit],
    tree: &Path,
    feature: u8,
    os: Os,
) -> Result<()> {
    let Some(files) = make_files(feature) else {
        return Ok(());
    };
    let read = |path: &Path| -> Result<make::Variables> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        Ok(make::read(&text, os.name()))
    };
    if files == SHARED_MAKE_FILE {
        let variables = read(&tree.join(files))?;
        for unit in units {
            let prefix = format!("{}_", unit.name);
            unit.build = BuildSettings::new(&unit.name, &variables, &prefix, "ADD_JAVAC_FLAGS");
        }
        return Ok(());
    }
    let modules = tree.join("make/modules");
    if !holds_module_file(&modules)? {
        bail!(
            "{} holds no {files}, so its modules' options are unknown",
            tree.display()
        );
    }
    for unit in units {
        let path = modules.join(&unit.name).join("Java.gmk");
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            // A module with nothing to add has no file of its own.
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        let variables = make::read(&text, os.name());
        unit.build = BuildSettings::new(&unit.name, &variables, "", "JAVAC_FLAGS");
    }
    Ok(())
}

/// Whether some directory under `modules`, a tree's `make/modules`, holds a
/// `Java.gmk`.
fn holds_module_file(modules: &Path) -> Result<bool> {
    let listing = || format!("listing {}", modules.display());
    let entries = match std::fs::read_dir(modules) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e).with_context(listing),
    };
    for entry in entries {
        if entry
            .with_context(listing)?
            .path()
            .join("Java.gmk")
            .is_file()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests;
