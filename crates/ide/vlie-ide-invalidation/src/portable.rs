// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a fingerprint reads of the paths of the workspace and its build, as
//! any checkout of the repository spells it.
//!
//! A path or a module named by its directory then hashes alike in each
//! worktree of a repository, and a usage list one of them stored under a
//! stamp is current in every other whose declarations are the same. Each path
//! is rewritten in the value that holds it, before anything formats that
//! value, because formatting escapes the separators of a Windows path.

use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use smol_str::{SmolStr, format_smolstr};
use vlie_salsa::{
    ClassOutputDirectory, Compilation, CompilationId, Db, ExtensionConfigFile, KotlinPluginConfig,
    KotlincOptions, PatchArchive, PlatformArchive,
};

/// A range in the store, as its two offsets, refused when the start comes
/// after the end, because a stored value is read across a trust boundary.
pub mod stored_range {
    use rowan::TextRange;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    /// Serialize `range` as `(start, end)`.
    pub fn serialize<S: Serializer>(range: &TextRange, s: S) -> Result<S::Ok, S::Error> {
        (u32::from(range.start()), u32::from(range.end())).serialize(s)
    }

    /// Deserialize a validated `(start, end)` pair into a `TextRange`.
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<TextRange, D::Error> {
        let (start, end) = <(u32, u32)>::deserialize(d)?;
        if start > end {
            return Err(serde::de::Error::custom("range starts after its end"));
        }
        Ok(TextRange::new(start.into(), end.into()))
    }
}

/// The workspace roots with what replaces each in a fingerprinted value, the
/// longest root first, so a root inside another is told from it.
///
/// The marker keeps each root's place, so files at one path below two roots
/// stay apart, and it starts with a NUL, which no path holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Portable(Vec<(SmolStr, SmolStr)>);

/// The markers of the workspace's roots.
#[salsa::tracked(returns(ref))]
pub fn portable(db: &dyn Db) -> Portable {
    let Some(assignments) = db.module_assignments() else {
        return Portable::default();
    };
    Portable::new(assignments.workspace_roots(db))
}

impl Portable {
    fn new<'a>(roots: impl IntoIterator<Item = &'a SmolStr>) -> Self {
        let mut markers: Vec<(SmolStr, SmolStr)> = roots
            .into_iter()
            .enumerate()
            .map(|(place, root)| (root.clone(), format_smolstr!("\0{place}")))
            .collect();
        markers.sort_by_key(|(root, _)| Reverse(root.len()));
        Self(markers)
    }

    /// `text`, a path or an argument that holds some, with every workspace
    /// root in it replaced by its marker.
    pub fn text<'a>(&self, text: &'a str) -> Cow<'a, str> {
        let mut text = Cow::Borrowed(text);
        for (root, marker) in &self.0 {
            if let Cow::Owned(replaced) = vlie_core::replace_root(&text, root, marker) {
                text = Cow::Owned(replaced);
            }
        }
        text
    }

    pub fn name(&self, name: &SmolStr) -> SmolStr {
        match self.text(name) {
            Cow::Borrowed(_) => name.clone(),
            Cow::Owned(replaced) => replaced.into(),
        }
    }

    pub fn names<'a, C: FromIterator<SmolStr>>(
        &self,
        names: impl IntoIterator<Item = &'a SmolStr>,
    ) -> C {
        names.into_iter().map(|name| self.name(name)).collect()
    }

    fn path(&self, path: &Path) -> PathBuf {
        // A path that isn't Unicode keeps naming its checkout.
        match path.to_str().map(|text| self.text(text)) {
            Some(Cow::Owned(replaced)) => PathBuf::from(replaced),
            _ => path.to_path_buf(),
        }
    }

    pub fn id(&self, id: &CompilationId) -> CompilationId {
        let CompilationId { module, name } = id;
        CompilationId {
            module: self.name(module),
            name: name.clone(),
        }
    }

    fn ids(&self, ids: &[CompilationId]) -> Vec<CompilationId> {
        ids.iter().map(|id| self.id(id)).collect()
    }

    fn by_path<V: Clone>(&self, map: &BTreeMap<PathBuf, V>) -> Arc<BTreeMap<PathBuf, V>> {
        let entries = map
            .iter()
            .map(|(path, value)| (self.path(path), value.clone()));
        Arc::new(entries.collect())
    }

    /// `compilation` with each path in it rewritten. The patterns name every
    /// field, so a new one is decided on here.
    pub fn compilation(&self, compilation: &Compilation) -> Compilation {
        let Compilation {
            target_platform,
            friend_compilations,
            kmp_depends_on,
            kotlinc,
            coordinates,
            archives,
            kmp_source_sets,
            depends_on,
            platform,
            kotlin_platform,
            patches,
            class_output_dir,
        } = compilation;
        Compilation {
            target_platform: *target_platform,
            friend_compilations: self.ids(friend_compilations),
            kmp_depends_on: self.ids(kmp_depends_on),
            kotlinc: kotlinc
                .as_deref()
                .map(|options| Arc::new(self.kotlinc(options))),
            coordinates: self.by_path(coordinates),
            archives: archives
                .as_deref()
                .map(|archives| archives.iter().map(|path| self.path(path)).collect()),
            kmp_source_sets: self.by_path(kmp_source_sets),
            depends_on: self.ids(depends_on),
            platform: platform
                .as_ref()
                .map(|PlatformArchive { path, release }| PlatformArchive {
                    path: self.path(path),
                    release: *release,
                }),
            kotlin_platform: kotlin_platform
                .as_ref()
                .map(|PlatformArchive { path, release }| PlatformArchive {
                    path: self.path(path),
                    release: *release,
                }),
            patches: patches
                .iter()
                .map(|PatchArchive { module, path }| PatchArchive {
                    module: module.clone(),
                    path: self.path(path),
                })
                .collect(),
            class_output_dir: match class_output_dir {
                ClassOutputDirectory::Present(path) => {
                    ClassOutputDirectory::Present(self.path(path))
                }
                ClassOutputDirectory::Absent => ClassOutputDirectory::Absent,
                ClassOutputDirectory::Unknown => ClassOutputDirectory::Unknown,
            },
        }
    }

    fn kotlinc(&self, options: &KotlincOptions) -> KotlincOptions {
        let KotlincOptions {
            compiler_version,
            language_version,
            api_version,
            jvm_target,
            jdk_release,
            module_name,
            opt_in,
            jvm_default,
            explicit_api,
            progressive,
            extra_warnings,
            experimental_checkers,
            nowarn,
            context_parameters,
            jsr305,
            jspecify_annotations,
            nullability_annotations,
            friend_paths,
            language_features,
            plugins,
            raw_args,
        } = options;
        KotlincOptions {
            compiler_version: *compiler_version,
            language_version: *language_version,
            api_version: *api_version,
            jvm_target: jvm_target.clone(),
            jdk_release: *jdk_release,
            module_name: module_name.clone(),
            opt_in: opt_in.clone(),
            jvm_default: jvm_default.clone(),
            explicit_api: explicit_api.clone(),
            progressive: *progressive,
            extra_warnings: *extra_warnings,
            experimental_checkers: *experimental_checkers,
            nowarn: *nowarn,
            context_parameters: *context_parameters,
            jsr305: jsr305.clone(),
            jspecify_annotations: jspecify_annotations.clone(),
            nullability_annotations: nullability_annotations.clone(),
            friend_paths: friend_paths.iter().map(|path| self.path(path)).collect(),
            language_features: *language_features,
            plugins: plugins
                .iter()
                .map(|KotlinPluginConfig { id, options }| KotlinPluginConfig {
                    id: self.name(id),
                    options: self.names(options),
                })
                .collect(),
            raw_args: raw_args
                .iter()
                .map(|argument| self.text(argument).into_owned())
                .collect(),
        }
    }

    /// `file` with its place and its imports rewritten. Its text is what an
    /// extension reads, so it stays.
    pub fn config_file(&self, file: &ExtensionConfigFile) -> ExtensionConfigFile {
        let ExtensionConfigFile {
            dir,
            name,
            text,
            imports,
        } = file;
        ExtensionConfigFile {
            dir: self.name(dir),
            name: name.clone(),
            text: text.clone(),
            imports: self.names(imports.iter()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A compilation whose every path is below `root`, spelled as a build
    /// tool on Windows does.
    fn compilation_at(root: &str) -> Compilation {
        let below = |path: &str| PathBuf::from(format!(r"{root}\{path}"));
        let id = CompilationId {
            module: root.replace('\\', "/").into(),
            name: "main".into(),
        };
        let coordinates = vlie_salsa::MavenCoordinates {
            gav: "g:lib:1".into(),
            classifier: None,
        };
        Compilation {
            friend_compilations: vec![id.clone()],
            kmp_depends_on: vec![id.clone()],
            kotlinc: Some(Arc::new(KotlincOptions {
                friend_paths: vec![below(r"build\classes")],
                plugins: vec![KotlinPluginConfig {
                    id: format!(r"{root}\plugin.jar").into(),
                    options: vec![format!(r"plugin:p:out={root}\build").into()],
                }],
                raw_args: vec![format!(r"-Xfriend-paths={root}\build\classes")],
                ..KotlincOptions::default()
            })),
            coordinates: Arc::new([(below("lib.jar"), coordinates)].into()),
            archives: Some([below("lib.jar"), PathBuf::from(r"C:\m2\a.jar")].into()),
            kmp_source_sets: Arc::new([(below("kmp.jar"), Arc::from([]))].into()),
            depends_on: vec![id],
            platform: Some(PlatformArchive {
                path: below(r"jdk\lib\modules"),
                release: Some(21),
            }),
            kotlin_platform: Some(PlatformArchive {
                path: below(r"jdk\lib\modules"),
                release: None,
            }),
            patches: [PatchArchive {
                module: "java.base".into(),
                path: below("patch.jar"),
            }]
            .into(),
            class_output_dir: ClassOutputDirectory::Present(below(r"build\classes\java\main")),
            ..Compilation::default()
        }
    }

    /// Two Windows checkouts whose build names every path with backslashes
    /// give one value, although a fingerprint formats it with escapes, and
    /// the root the database holds is the canonical one with its prefix.
    #[test]
    fn a_compilation_reads_alike_in_two_windows_checkouts() {
        let at = |drive_path: &str| {
            let root = SmolStr::new(format!(r"\\?\{}", drive_path.replace('\\', "/")));
            Portable::new([&root]).compilation(&compilation_at(drive_path))
        };
        let main = at(r"C:\w\main");
        assert_eq!(main, at(r"C:\w\sibling"));
        let text = format!("{main:?}");
        assert!(
            !text.contains("main\\\\") && !text.contains(r"C:\\w"),
            "{text}"
        );
        assert!(text.contains(r"C:\\m2\\a.jar"), "{text}");
    }
}
