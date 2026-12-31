// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which staged file a path that a tool printed names.

use std::path::{Component, Path, PathBuf};

use rustc_hash::FxHashMap;

/// The staged files of one tool run, by the paths the tool may print for
/// them: absolute, relative to the directory it ran in, or relative to a
/// project root the oracle doesn't know, which only a path's last components
/// tell.
pub(super) struct StagedPaths<T> {
    ran_in: PathBuf,
    exact: FxHashMap<PathBuf, T>,
    /// Each file's whole path, by its file name.
    by_name: FxHashMap<String, Vec<(Vec<String>, T)>>,
}

impl<T: Copy> StagedPaths<T> {
    /// The paths of `files`, as a tool that ran in `ran_in` prints them.
    pub(super) fn new<'a>(
        ran_in: PathBuf,
        files: impl IntoIterator<Item = (&'a Path, T)>,
    ) -> Self {
        let mut exact = FxHashMap::default();
        let mut by_name: FxHashMap<String, Vec<(Vec<String>, T)>> = FxHashMap::default();
        for (path, file) in files {
            exact.insert(path.to_path_buf(), file);
            let components = components(&path.to_string_lossy());
            if let Some(name) = components.last().cloned() {
                by_name.entry(name).or_default().push((components, file));
            }
        }
        Self {
            ran_in,
            exact,
            by_name,
        }
    }

    /// The one file `printed` names, or `None` when it names no staged file
    /// or more than one. A path that isn't a file's own matches by whole
    /// components, so `a.kt` never names `ba.kt`, and a path two files share
    /// establishes no source identity.
    pub(super) fn find(&self, printed: &str) -> Option<T> {
        if let Some(&file) = self.exact.get(&self.ran_in.join(printed)) {
            return Some(file);
        }
        let printed = components(printed);
        let mut named = self
            .by_name
            .get(printed.last()?)?
            .iter()
            .filter(|(path, _)| path.ends_with(&printed));
        let (_, file) = named.next()?;
        named.next().is_none().then_some(*file)
    }
}

/// The names in `path`, whichever separator it is written with.
fn components(path: &str) -> Vec<String> {
    Path::new(&path.replace('\\', "/"))
        .components()
        .filter_map(|c| match c {
            Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_printed_path_names_a_staged_file_by_whole_components_only() {
        let one = StagedPaths::new(
            PathBuf::from("/elsewhere"),
            [
                (Path::new("/w/src/m0/a.kt"), "a"),
                (Path::new("/w/src/m0/ba.kt"), "ba"),
            ],
        );
        assert_eq!(one.find("/w/src/m0/a.kt"), Some("a"));
        assert_eq!(one.find("src/m0/ba.kt"), Some("ba"));
        assert_eq!(one.find("./a.kt"), Some("a"));
        assert_eq!(one.find("a.kt"), Some("a"));
        assert_eq!(one.find("c.kt"), None);
        assert_eq!(one.find("m0"), None);
        assert_eq!(one.find(""), None);

        let twins = [(Path::new("/w/a.kt"), "w"), (Path::new("/w/x/w/a.kt"), "x")];
        let elsewhere = StagedPaths::new(PathBuf::from("/elsewhere"), twins);
        assert_eq!(elsewhere.find("a.kt"), None);
        assert_eq!(elsewhere.find("x/w/a.kt"), Some("x"));
        // The directory the tool ran in settles what the names leave open.
        let root = StagedPaths::new(PathBuf::from("/"), twins);
        assert_eq!(root.find("w/a.kt"), Some("w"));
    }
}
