// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The packaged scripts a workspace may run: the bundled ones and, once the
//! user trusts the workspace, those under its `.vlie/extensions/`.
//!
//! Listing a script reads its manifest and its entry file and evaluates
//! neither, so the command line and MCP can show its arguments without
//! running it (REQ-0789).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use smol_str::SmolStr;
use vlie_starlark::manifest::ScriptManifest;
use vlie_starlark::{BUNDLED_SCRIPTS, ExtensionOrigin, Manifest, Stability, sandbox};

use crate::extensions::{
    ExtensionTrust, ProjectManifests, RefusedExtension, project_manifests, read_entry,
};

/// One packaged script, ready to be listed or run by its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackagedScript {
    /// Where the extension came from.
    pub origin: ExtensionOrigin,
    /// Its name, description and argument declaration.
    pub manifest: ScriptManifest,
    /// The calls its API range admits.
    pub stability: Stability,
    /// The entry file's text.
    pub entry: Arc<str>,
}

/// The scripts available to a workspace and the ones left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CollectedScripts {
    /// The scripts by the name they are called by.
    pub scripts: BTreeMap<SmolStr, PackagedScript>,
    /// Extensions that couldn't be loaded.
    pub refused: Vec<RefusedExtension>,
    /// Extension directories skipped for lack of trust.
    pub skipped: Vec<PathBuf>,
}

/// Collect the bundled scripts and, for a trusted workspace, the project's.
///
/// A project extension replaces a bundled one of the same ID. A name two
/// scripts share calls the bundled one, or neither of two project scripts.
/// The script left out is refused, so a name always means one script.
pub fn collect_scripts(project_root: &Path, trust: ExtensionTrust) -> CollectedScripts {
    collect(project_root, trust, |dir, entry| {
        read_entry(dir, entry).and_then(|text| {
            // The parse finds a syntax error or a `load` without running the file.
            sandbox::parse(entry, &text).map_err(|e| e.to_string())?;
            Ok(Arc::from(text))
        })
    })
}

/// What the manifests of those scripts say, reading no source file: each
/// entry of a project script is empty, and one that can't run is listed too.
pub fn list_scripts(project_root: &Path, trust: ExtensionTrust) -> CollectedScripts {
    collect(project_root, trust, |_, _| Ok(Arc::from("")))
}

/// [`collect_scripts`], with `entry_of` reading a project script's entry.
fn collect(
    project_root: &Path,
    trust: ExtensionTrust,
    entry_of: impl Fn(&Path, &str) -> Result<Arc<str>, String>,
) -> CollectedScripts {
    let ProjectManifests {
        by_id,
        mut refused,
        skipped,
    } = project_manifests(project_root, trust);
    let mut scripts = BTreeMap::new();
    for bundled in BUNDLED_SCRIPTS {
        match Manifest::parse(bundled.manifest) {
            Ok(manifest) if by_id.contains_key(&manifest.id) => {}
            Ok(manifest) => {
                let entry = Arc::from(bundled.entry);
                if let Some(script) = packaged(ExtensionOrigin::Bundled, &manifest, entry) {
                    scripts.insert(script.manifest.name.clone(), script);
                }
            }
            Err(e) => refused.push(RefusedExtension {
                location: "bundled".into(),
                reason: e.to_string(),
            }),
        }
    }
    let mut by_name: BTreeMap<SmolStr, Vec<PackagedScript>> = BTreeMap::new();
    for project in by_id.into_values() {
        let Some(declared) = &project.manifest.script else {
            continue;
        };
        match entry_of(&project.dir, &declared.entry) {
            Ok(entry) => {
                let origin = ExtensionOrigin::Project(project.dir);
                if let Some(script) = packaged(origin, &project.manifest, entry) {
                    by_name
                        .entry(script.manifest.name.clone())
                        .or_default()
                        .push(script);
                }
            }
            Err(reason) => refused.push(RefusedExtension::project(&project.dir, reason)),
        }
    }
    let bundled: BTreeSet<SmolStr> = scripts.keys().cloned().collect();
    for (name, mut same) in by_name {
        if same.len() == 1 && !bundled.contains(&name) {
            scripts.extend(same.pop().map(|script| (name, script)));
            continue;
        }
        refused.extend(same.iter().map(|script| RefusedExtension {
            location: match &script.origin {
                ExtensionOrigin::Project(dir) => dir.display().to_string(),
                ExtensionOrigin::Bundled => name.to_string(),
            },
            reason: format!("another script is also named `{name}`"),
        }));
    }
    CollectedScripts {
        scripts,
        refused,
        skipped,
    }
}

fn packaged(
    origin: ExtensionOrigin,
    manifest: &Manifest,
    entry: Arc<str>,
) -> Option<PackagedScript> {
    Some(PackagedScript {
        origin,
        manifest: manifest.script.clone()?,
        stability: manifest.script_stability(),
        entry,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::ExtensionHost as _;

    fn write(root: &Path, dir: &str, name: &str, entry: &str) {
        let dir = root.join(crate::PROJECT_EXTENSIONS_DIR).join(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let id = dir.file_name().unwrap().to_string_lossy().into_owned();
        std::fs::write(
            dir.join(vlie_starlark::MANIFEST_FILE),
            format!(
                "[extension]\nid = \"{id}\"\nversion = \"1.0.0\"\napi = \">=2.0, <3.0\"\n\
                 kinds = [\"script\"]\n\n[script]\nentry = \"main.star\"\nname = \"{name}\"\n\
                 description = \"Counts\"\n"
            ),
        )
        .unwrap();
        std::fs::write(dir.join("main.star"), entry).unwrap();
    }

    fn names(found: &CollectedScripts) -> Vec<&str> {
        found.scripts.keys().map(SmolStr::as_str).collect()
    }

    const ENTRY: &str = "def main(args):\n    return 1\n";

    /// REQ-0792: an untrusted workspace's scripts are skipped unread, and
    /// trust lists them beside the bundled one.
    #[test]
    fn a_workspace_script_is_listed_only_in_a_trusted_workspace() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), "one", "count", ENTRY);
        let untrusted = collect_scripts(root.path(), ExtensionTrust::Untrusted);
        assert_eq!(names(&untrusted), ["deprecated-callers"]);
        assert_eq!(untrusted.skipped.len(), 1);
        let trusted = collect_scripts(root.path(), ExtensionTrust::Trusted);
        assert_eq!(names(&trusted), ["count", "deprecated-callers"]);
        assert_eq!(trusted.skipped, Vec::<PathBuf>::new());
        // The plugin collector leaves the script alone.
        let plugins = crate::collect_extensions(root.path(), ExtensionTrust::Trusted);
        assert_eq!(plugins.refused, Vec::new());
        let bundled = vlie_starlark::StarlarkHost::bundled_sources();
        assert_eq!(plugins.host.extensions().len(), bundled.len());
    }

    /// Listing reads manifests alone, so a script whose entry is missing is
    /// listed and an untrusted workspace's directories stay unread.
    #[test]
    fn a_listing_reads_no_entry_file() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), "one", "count", ENTRY);
        let entry = root
            .path()
            .join(crate::PROJECT_EXTENSIONS_DIR)
            .join("one/main.star");
        std::fs::remove_file(entry).unwrap();
        let listed = list_scripts(root.path(), ExtensionTrust::Trusted);
        assert_eq!(names(&listed), ["count", "deprecated-callers"]);
        assert_eq!(listed.refused, Vec::new());
        let untrusted = list_scripts(root.path(), ExtensionTrust::Untrusted);
        assert_eq!(names(&untrusted), ["deprecated-callers"]);
    }

    /// REQ-0796: a name calls one script, so a project script that takes a
    /// bundled script's name or another project script's is refused.
    #[test]
    fn a_name_two_scripts_share_is_refused() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), "a", "same", ENTRY);
        write(root.path(), "b", "same", ENTRY);
        write(root.path(), "c", "deprecated-callers", ENTRY);
        write(root.path(), "d", "broken", "def main(args:\n");
        let found = collect_scripts(root.path(), ExtensionTrust::Trusted);
        assert_eq!(names(&found), ["deprecated-callers"]);
        assert_eq!(
            found.scripts["deprecated-callers"].origin,
            ExtensionOrigin::Bundled
        );
        assert_eq!(found.refused.len(), 4);
    }
}
