// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The packaged scripts a workspace may run: the bundled ones and, once the
//! user trusts the workspace, those under its `.vlie/extensions/`.
//!
//! Listing a script reads its manifest alone and neither reads nor evaluates
//! its entry file, so the command line and MCP can show its arguments without
//! running it (REQ-0789).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use smol_str::SmolStr;
use vlie_extension_starlark::manifest::ScriptManifest;
use vlie_extension_starlark::{BUNDLED_SCRIPTS, ExtensionOrigin, Manifest, Stability, sandbox};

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
                for declared in [manifest.script.as_ref(), manifest.transform.as_ref()]
                    .into_iter()
                    .flatten()
                {
                    let script = packaged(
                        ExtensionOrigin::Bundled,
                        declared,
                        manifest.script_stability(),
                        Arc::clone(&entry),
                    );
                    scripts.insert(script.manifest.name.clone(), script);
                }
            }
            Err(e) => refused.push(RefusedExtension {
                location: "bundled".into(),
                reason: e.to_string(),
            }),
        }
    }
    let mut by_name: BTreeMap<SmolStr, Vec<(PathBuf, ScriptManifest, Stability)>> = BTreeMap::new();
    for project in by_id.into_values() {
        let stability = project.manifest.script_stability();
        for declared in [
            project.manifest.script.as_ref(),
            project.manifest.transform.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            by_name.entry(declared.name.clone()).or_default().push((
                project.dir.clone(),
                declared.clone(),
                stability,
            ));
        }
    }
    for (name, mut same) in by_name {
        if same.len() == 1 && !scripts.contains_key(&name) {
            if let Some((dir, declared, stability)) = same.pop() {
                match entry_of(&dir, &declared.entry) {
                    Ok(entry) => {
                        let script =
                            packaged(ExtensionOrigin::Project(dir), &declared, stability, entry);
                        scripts.insert(name, script);
                    }
                    Err(reason) => refused.push(RefusedExtension::project(&dir, reason)),
                }
            }
            continue;
        }
        refused.extend(same.iter().map(|(dir, _, _)| {
            RefusedExtension::project(dir, format!("another script is also named `{name}`"))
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
    manifest: &ScriptManifest,
    stability: Stability,
    entry: Arc<str>,
) -> PackagedScript {
    PackagedScript {
        origin,
        manifest: manifest.clone(),
        stability,
        entry,
    }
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
            dir.join(vlie_extension_starlark::MANIFEST_FILE),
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
        assert_eq!(
            names(&untrusted),
            ["deprecated-callers", "replace-deprecated-call"]
        );
        assert_eq!(untrusted.skipped.len(), 1);
        let trusted = collect_scripts(root.path(), ExtensionTrust::Trusted);
        assert_eq!(
            names(&trusted),
            ["count", "deprecated-callers", "replace-deprecated-call"]
        );
        assert_eq!(trusted.skipped, Vec::<PathBuf>::new());
        // The plugin collector leaves the script alone.
        let plugins = crate::collect_extensions(root.path(), ExtensionTrust::Trusted);
        assert_eq!(plugins.refused, Vec::new());
        let bundled = vlie_extension_starlark::StarlarkHost::bundled_sources();
        assert_eq!(plugins.host.extensions().len(), bundled.len());
    }

    #[test]
    fn transform_discovery_preserves_preconditions() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), "one", "count", ENTRY);
        let path = root
            .path()
            .join(crate::PROJECT_EXTENSIONS_DIR)
            .join("one")
            .join(vlie_extension_starlark::MANIFEST_FILE);
        let manifest = std::fs::read_to_string(&path)
            .unwrap()
            .replace("kinds = [\"script\"]", "kinds = [\"transform\"]")
            .replace(
                "[script]",
                "[transform]\napplies_to = [\"com.acme.Clock.now\"]",
            );
        std::fs::write(path, manifest).unwrap();
        let scripts = collect_scripts(root.path(), ExtensionTrust::Trusted);
        assert!(scripts.refused.is_empty());
        assert_eq!(
            scripts.scripts["count"]
                .manifest
                .applies_to
                .as_ref()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(scripts.scripts["count"].entry.as_ref(), ENTRY);
        assert!(
            !collect_scripts(root.path(), ExtensionTrust::Untrusted)
                .scripts
                .contains_key("count")
        );
    }

    #[test]
    fn script_and_transform_are_discovered_from_one_extension() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), "one", "count", ENTRY);
        let dir = root.path().join(crate::PROJECT_EXTENSIONS_DIR).join("one");
        let path = dir.join(vlie_extension_starlark::MANIFEST_FILE);
        let manifest = std::fs::read_to_string(&path).unwrap().replace(
            "kinds = [\"script\"]",
            "kinds = [\"script\", \"transform\"]",
        ) + r#"
[transform]
entry = "transform.star"
name = "transform-count"
description = "Transforms files."
applies_to = ["p.Clock.now"]
"#;
        let transform_entry = "def main(args):\n    return 2\n";
        std::fs::write(path, manifest).unwrap();
        std::fs::write(dir.join("transform.star"), transform_entry).unwrap();
        let scripts = collect_scripts(root.path(), ExtensionTrust::Trusted);
        assert!(scripts.refused.is_empty());
        assert_eq!(
            names(&scripts),
            [
                "count",
                "deprecated-callers",
                "replace-deprecated-call",
                "transform-count"
            ]
        );
        assert_eq!(scripts.scripts["count"].entry.as_ref(), ENTRY);
        assert!(scripts.scripts["count"].manifest.applies_to.is_none());
        assert_eq!(
            scripts.scripts["transform-count"].entry.as_ref(),
            transform_entry
        );
        assert!(
            scripts.scripts["transform-count"]
                .manifest
                .applies_to
                .is_some()
        );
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
        assert_eq!(
            names(&listed),
            ["count", "deprecated-callers", "replace-deprecated-call"]
        );
        assert_eq!(listed.refused, Vec::new());
        let untrusted = list_scripts(root.path(), ExtensionTrust::Untrusted);
        assert_eq!(
            names(&untrusted),
            ["deprecated-callers", "replace-deprecated-call"]
        );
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
        assert_eq!(
            names(&found),
            ["deprecated-callers", "replace-deprecated-call"]
        );
        assert_eq!(
            found.scripts["deprecated-callers"].origin,
            ExtensionOrigin::Bundled
        );
        assert_eq!(found.refused.len(), 4);
    }

    #[test]
    fn duplicate_script_name_with_broken_entry_is_refused_in_both_list_and_collect() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), "a", "dup-broken", ENTRY);
        write(root.path(), "b", "dup-broken", "def main(args:\n");

        let listed = list_scripts(root.path(), ExtensionTrust::Trusted);
        let collected = collect_scripts(root.path(), ExtensionTrust::Trusted);
        assert!(!listed.scripts.contains_key("dup-broken"));
        assert!(!collected.scripts.contains_key("dup-broken"));
        assert_eq!(listed.refused.len(), 2, "{:?}", listed.refused);
        assert_eq!(collected.refused.len(), 2, "{:?}", collected.refused);
    }
}
