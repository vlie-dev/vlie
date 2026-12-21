// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask bench workspace`: the memory and latency goals measured on a
//! workspace the size they're stated for (ADR-0435).
//!
//! The record states its memory and latency goals for workspaces of 100,000
//! files, and no corpus project comes near that. This command assembles one
//! from the synced corpus: it links whole copies of every project into one
//! tree until the tree holds the requested number of source files, and writes
//! one `.vlie/project.json` that names each copy's modules under an id of its
//! own. It then runs `vlie bench workspace` on the tree, which measures itself
//! in-process and reports the minimum and spread of repeated runs.
//!
//! Copies are hard links where the filesystem allows, so a 100,000-file tree
//! costs directory entries and no file data. Each copy is a module of its own,
//! so the workspace has the module count a monorepo of that size would have;
//! copies repeat each other's packages, so cross-module name resolution is
//! less varied than in a real monorepo, which ADR-0435 accepts.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::Args;
use vlie_project::{ModuleConfig, ProjectConfig};

/// Arguments of `cargo xtask bench workspace`.
#[derive(Args)]
pub(crate) struct WorkspaceBenchArgs {
    /// Source files the assembled workspace holds at least.
    #[arg(long, default_value = "100000")]
    pub files: usize,
    /// Where the workspace is assembled; reused when it already holds one.
    #[arg(long)]
    pub out: Option<PathBuf>,
    /// Runs of `vlie bench workspace`; the minimum and spread are reported.
    #[arg(long, default_value = "5")]
    pub runs: usize,
    /// Files sampled for the retained-memory measurement.
    #[arg(long, default_value = "500")]
    pub sample: usize,
    /// Assemble the workspace and stop.
    #[arg(long)]
    pub assemble_only: bool,
}

/// Assemble the workspace, then run the in-process benchmark on it.
pub(crate) fn run(args: &WorkspaceBenchArgs) -> Result<()> {
    let root = super::probe::workspace_root()?;
    let corpus = root.join("tests/.cache/check-corpus");
    let out = args
        .out
        .clone()
        .unwrap_or_else(|| root.join("tests/.cache/workspace-bench"));

    let marker = out.join(".vlie/project.json");
    if marker.exists() {
        eprintln!("Reusing the workspace at {}", out.display());
    } else {
        let files = assemble(&corpus, &out, args.files)?;
        eprintln!("Assembled {files} source files at {}", out.display());
    }
    if args.assemble_only {
        return Ok(());
    }

    let (binary, _profile) = super::probe::benchmark_binary(&root)?;
    let status = Command::new(&binary)
        .args(["bench", "workspace"])
        .arg(&out)
        .args(["--runs", &args.runs.to_string()])
        .args(["--sample", &args.sample.to_string()])
        .status()
        .with_context(|| format!("running {}", binary.display()))?;
    if !status.success() {
        bail!("vlie bench workspace failed: {status}");
    }
    Ok(())
}

/// One corpus project's synced model and the source files its roots hold.
struct Template {
    name: String,
    config: ProjectConfig,
    files: usize,
}

/// Link copies of every synced corpus project under `out` until it holds at
/// least `target` source files, and write the combined project model.
fn assemble(corpus: &Path, out: &Path, target: usize) -> Result<usize> {
    let templates = templates(corpus)?;
    let per_copy: usize = templates.iter().map(|t| t.files).sum();
    if per_copy == 0 {
        bail!(
            "no synced corpus project under {}; run `mise run check-corpus` once to fetch and sync them",
            corpus.display()
        );
    }

    let mut combined = ProjectConfig {
        version: 2,
        synced_at: None,
        build_system: Some("workspace-bench".to_owned()),
        modules: Vec::new(),
        jar_pool: Vec::new(),
        working_set: Vec::new(),
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
    };
    // Each project's jar pool enters the combined pool once; its copies share
    // the entries, so the pool stays the size of one corpus.
    let mut pool_offsets = Vec::with_capacity(templates.len());
    for template in &templates {
        pool_offsets.push(combined.jar_pool.len());
        combined
            .jar_pool
            .extend(template.config.jar_pool.iter().cloned());
    }

    let mut files = 0;
    let mut copy = 0;
    while files < target {
        for (template, &offset) in templates.iter().zip(&pool_offsets) {
            let prefix = format!("c{copy}/{}", template.name);
            for module in &template.config.modules {
                let (module, linked) = copy_module(module, &out.join(&prefix), &prefix, offset)?;
                files += linked;
                combined.modules.push(module);
            }
        }
        copy += 1;
    }

    let model = out.join(".vlie/project.json");
    std::fs::create_dir_all(model.parent().context("model path has a parent")?)?;
    std::fs::write(&model, serde_json::to_vec_pretty(&combined)?)
        .with_context(|| format!("writing {}", model.display()))?;
    Ok(files)
}

/// The synced corpus projects, in name order, with their file counts.
fn templates(corpus: &Path) -> Result<Vec<Template>> {
    let mut templates = Vec::new();
    let entries =
        std::fs::read_dir(corpus).with_context(|| format!("reading {}", corpus.display()))?;
    for entry in entries {
        let dir = entry?.path();
        let model = dir.join(".vlie/project.json");
        if !model.exists() {
            continue;
        }
        let config: ProjectConfig = serde_json::from_slice(&std::fs::read(&model)?)
            .with_context(|| format!("reading {}", model.display()))?;
        let files = config
            .modules
            .iter()
            .flat_map(|m| &m.source_roots)
            .map(|r| source_files(Path::new(&r.path)).count())
            .sum();
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        templates.push(Template {
            name,
            config,
            files,
        });
    }
    templates.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(templates)
}

/// The `.java` and `.kt` files under `root`.
fn source_files(root: &Path) -> impl Iterator<Item = walkdir::DirEntry> {
    walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .filter(|e| {
            e.path()
                .extension()
                .is_some_and(|x| x == "java" || x == "kt")
        })
}

/// `module` with its source roots linked under `dest` and its ids prefixed,
/// and the number of files linked.
fn copy_module(
    module: &ModuleConfig,
    dest: &Path,
    prefix: &str,
    pool_offset: usize,
) -> Result<(ModuleConfig, usize)> {
    let module_dir = dest.join(sanitize(&module.id));
    let mut linked = 0;
    let mut source_roots = Vec::with_capacity(module.source_roots.len());
    for (index, source_root) in module.source_roots.iter().enumerate() {
        let from = Path::new(&source_root.path);
        let to = module_dir.join(format!("r{index}"));
        for file in source_files(from) {
            let relative = file.path().strip_prefix(from)?;
            let target = to.join(relative);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            if std::fs::hard_link(file.path(), &target).is_err() {
                std::fs::copy(file.path(), &target)
                    .with_context(|| format!("copying {}", file.path().display()))?;
            }
            linked += 1;
        }
        let mut root = source_root.clone();
        root.path = to.to_string_lossy().into_owned();
        source_roots.push(root);
    }

    let mut copied = module.clone();
    copied.id = format!("{prefix}:{}", module.id);
    copied.display_name = Some(copied.id.clone());
    copied.path = Some(module_dir.to_string_lossy().into_owned());
    copied.source_roots = source_roots;
    for dependency_ref in &mut copied.dependency_refs {
        dependency_ref.index += pool_offset;
    }
    copied.module_deps = module
        .module_deps
        .iter()
        .map(|dep| {
            let mut dep = dep.clone();
            dep.id = format!("{prefix}:{}", dep.id);
            dep
        })
        .collect();
    Ok((copied, linked))
}

/// A module id as one path segment.
fn sanitize(id: &str) -> String {
    let cleaned: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "root".to_owned()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_module_id_becomes_one_path_segment() {
        assert_eq!(sanitize(":core:api"), "_core_api");
        assert_eq!(sanitize(""), "root");
    }
}
