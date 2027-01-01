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
