// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask bench workspace`: the memory and latency goals measured on a
//! workspace the size they're stated for (ADR-0435).
//!
//! The 100,000-file default measures the memory goal. Pass `--files 50000`
//! to measure the cold and warm startup targets (REQ-3903 and REQ-3904).
//! Use a separate `--out` for each size when reusing assembled workspaces.
//! Assembly links files from the synced corpus up to the requested count and
//! writes one `.vlie/project.json` with prefixed module IDs. It then runs
//! `vlie bench workspace` to measure startup and memory in fresh processes.
//!
//! Copies are hard links where the filesystem allows, so a 100,000-file tree
//! costs directory entries and no file data. Each copy is a module of its own,
//! so the workspace has the module count a monorepo of that size would have;
//! copies repeat each other's packages, so cross-module name resolution is
//! less varied than in a real monorepo, which ADR-0435 accepts.

use std::io::ErrorKind;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, anyhow, bail, ensure};
use clap::Args;
use vlie_sync_dispatch::sync::{PROJECT_CONFIG_VERSION, SourceRootConfig};
use vlie_sync_dispatch::{ClasspathItem, ModuleConfig, ProjectConfig};

use vlie_bench_harness::record::Conditions;

/// Arguments of `cargo xtask bench workspace`.
#[derive(Args)]
pub struct WorkspaceBenchArgs {
    /// Source files to link when assembling a new workspace.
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
pub fn run(args: &WorkspaceBenchArgs) -> Result<()> {
    ensure!(args.files > 0, "--files must be at least 1");
    ensure!(args.runs > 0, "--runs must be at least 1");
    let root = super::probe::workspace_root()?;
    let corpus = root.join("tests/.cache/check-corpus");
    let out = match &args.out {
        Some(path) => std::path::absolute(path)?,
        None => root.join("tests/.cache/workspace-bench"),
    };

    let marker = out.join(".vlie/project.json");
    if marker.exists() {
        writeln!(
            std::io::stderr(),
            "Reusing the workspace at {}",
            out.display()
        )
        .expect("failed printing to stderr");
    } else {
        let files = assemble(&corpus, &out, args.files)?;
        writeln!(
            std::io::stderr(),
            "Assembled {files} source files at {}",
            out.display()
        )
        .expect("failed printing to stderr");
    }
    if args.assemble_only {
        return Ok(());
    }

    let (binary, profile) = super::probe::benchmark_binary(&root)?;
    let mut conditions = Conditions::current(profile, Some(1), true);
    if args.runs > 1 {
        conditions.cache = "cold-then-warm".to_owned();
    }
    writeln!(std::io::stderr(), "{}", conditions.describe()).expect("failed printing to stderr");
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
pub struct Template {
    pub name: String,
    pub config: ProjectConfig,
    /// The files under each source root of each module, in the model's order.
    pub files: Vec<Vec<Vec<PathBuf>>>,
}

/// The combined model of an assembled workspace and the links that fill it.
pub struct Plan {
    pub config: ProjectConfig,
    /// Each source file and the path it is linked at.
    pub links: Vec<(PathBuf, PathBuf)>,
}

impl Template {
    /// The number of files one copy of the project links.
    fn file_count(&self) -> usize {
        self.files.iter().flatten().map(Vec::len).sum()
    }
}

/// Link `target` source files under `out` and write the combined project model.
///
/// # Errors
///
/// Returns `Err` when `out` already holds files: an assembly cut short leaves
/// links there that no model describes, and its leftovers would be measured.
pub fn assemble(corpus: &Path, out: &Path, target: usize) -> Result<usize> {
    let occupied = match std::fs::read_dir(out) {
        Ok(mut entries) => entries.next().is_some(),
        Err(error) if error.kind() == ErrorKind::NotFound => false,
        Err(error) => return Err(error).with_context(|| format!("reading {}", out.display())),
    };
    ensure!(
        !occupied,
        "{} holds files and no .vlie/project.json, as an interrupted assembly leaves them; \
         remove it or pass another --out",
        out.display()
    );
    let templates = templates(corpus)?;
    if templates.iter().all(|template| template.file_count() == 0) {
        bail!(
            "no synced corpus sources under {}; run `mise run corpus-prepare` first",
            corpus.display()
        );
    }
    let Plan { config, links } = plan(&templates, out, target)?;
    for (file, path) in &links {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        link(file, path)?;
    }
    vlie_sync_dispatch::write_project_config(out, &config)
        .with_context(|| format!("writing workspace model under {}", out.display()))?;
    Ok(links.len())
}

/// The workspace under `out` that repeats the `templates` until it holds
/// `target` source files.
///
/// # Errors
///
/// Returns `Err` when the templates hold no file, which would never reach the
/// target.
pub fn plan(templates: &[Template], out: &Path, target: usize) -> Result<Plan> {
    ensure!(
        templates.iter().any(|template| template.file_count() > 0),
        "the templates hold no source file"
    );
    let mut combined = ProjectConfig {
        model_features: 0,
        version: PROJECT_CONFIG_VERSION,
        synced_at: None,
        build_system: Some("workspace-bench".to_owned()),
        modules: Vec::new(),
        jar_pool: Vec::new(),
        working_set: Vec::new(),
        // The copied edges describe the synthetic graph. Unrelated copies
        // must keep their own sources, even when the file contents match.
        module_edges_complete: Some(true),
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
    };
    // Each project's jar pool enters the combined pool once; its copies share
    // the entries, so the pool stays the size of one corpus.
    let mut pool_offsets = Vec::with_capacity(templates.len());
    for template in templates {
        pool_offsets.push(combined.jar_pool.len());
        combined
            .jar_pool
            .extend(template.config.jar_pool.iter().cloned());
    }

    let mut links = Vec::new();
    let mut round = 0;
    while links.len() < target {
        for (template, &offset) in templates.iter().zip(&pool_offsets) {
            if links.len() == target {
                break;
            }
            let prefix = format!("c{round}/{}", template.name);
            for (module, sources) in template.config.modules.iter().zip(&template.files) {
                let placement = Placement {
                    dest: &out.join(&prefix),
                    prefix: &prefix,
                    pool_offset: offset,
                    limit: target - links.len(),
                };
                let module = copy_module(module, sources, &placement, &mut links)?;
                combined.modules.push(module);
            }
        }
        round += 1;
    }
    Ok(Plan {
        config: combined,
        links,
    })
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
        let Some(mut config) = vlie_sync_dispatch::load_project_config(&dir)
            .with_context(|| format!("reading {}", model.display()))?
        else {
            continue;
        };
        // The model reader makes source roots relative to their original project.
        for module in &mut config.modules {
            let roots = module.source_roots.iter_mut().map(|root| &mut root.path);
            let compilation_roots = module
                .compilations
                .iter_mut()
                .flat_map(|compilation| &mut compilation.source_roots);
            for path in roots.chain(compilation_roots) {
                *path = dir.join(&*path).to_string_lossy().into_owned();
            }
        }
        let files = config
            .modules
            .iter()
            .map(|module| module.source_roots.iter().map(root_files).collect())
            .collect::<Result<_>>()?;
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

/// The `.java` and `.kt` files under a configured source root, none under one
/// that states no language. An absent root (such as a Maven module's default
/// `src/test/java` when no tests exist) contributes zero files; any other
/// traversal error is propagated.
fn root_files(root: &SourceRootConfig) -> Result<Vec<PathBuf>> {
    let path = Path::new(&root.path);
    let mut files = Vec::new();
    if root.language.is_none() {
        return Ok(files);
    }
    for entry in walkdir::WalkDir::new(path).sort_by_file_name() {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error)
                if error.depth() == 0
                    && error
                        .io_error()
                        .is_some_and(|io| io.kind() == ErrorKind::NotFound) =>
            {
                return Ok(files);
            }
            Err(error) => {
                return Err(error).with_context(|| format!("listing {}", path.display()));
            }
        };
        if !entry.file_type().is_file()
            || !entry
                .path()
                .extension()
                .is_some_and(|x| x == "java" || x == "kt")
        {
            continue;
        }
        if entry
            .path()
            .strip_prefix(path)
            .is_ok_and(|relative| !root.excludes_path(relative))
        {
            files.push(entry.into_path());
        }
    }
    Ok(files)
}

/// Where one copy of a project goes and how its model changes.
struct Placement<'a> {
    /// The directory the project's modules are linked under.
    dest: &'a Path,
    /// What each module id is prefixed with.
    prefix: &'a str,
    /// Where the project's jar pool starts in the combined one.
    pool_offset: usize,
    /// The most files to link.
    limit: usize,
}

/// `module` with `sources`, the files under each of its source roots, placed
/// as `placement` says and its ids prefixed. The links that place them are
/// added to `links`.
fn copy_module(
    module: &ModuleConfig,
    sources: &[Vec<PathBuf>],
    placement: &Placement<'_>,
    links: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<ModuleConfig> {
    let &Placement {
        dest,
        prefix,
        pool_offset,
        limit,
    } = placement;
    let module_dir = dest.join(sanitize(&module.id));
    let mut linked = 0;
    let mut source_roots = Vec::with_capacity(module.source_roots.len());
    for (index, (source_root, files)) in module.source_roots.iter().zip(sources).enumerate() {
        let from = Path::new(&source_root.path);
        let to = module_dir.join(format!("r{index}"));
        let before = linked;
        for file in files.iter().take(limit - linked) {
            let relative = file.strip_prefix(from)?;
            links.push((file.clone(), to.join(relative)));
            linked += 1;
        }
        if linked > before {
            let mut root = source_root.clone();
            root.path = to.to_string_lossy().into_owned();
            source_roots.push((source_root.path.as_str(), root));
        }
    }

    let mut copied = module.clone();
    copied.id = format!("{prefix}:{}", module.id);
    copied.display_name = Some(copied.id.clone());
    copied.path = Some(module_dir.to_string_lossy().into_owned());
    for compilation in &mut copied.compilations {
        compilation.source_roots.retain_mut(|path| {
            let Some((_, root)) = source_roots.iter().find(|(original, _)| *original == path)
            else {
                return false;
            };
            path.clone_from(&root.path);
            true
        });
    }
    let compilation_classpaths = copied
        .compilations
        .iter_mut()
        .flat_map(|compilation| &mut compilation.classpath);
    for item in copied
        .exported_classpath
        .iter_mut()
        .chain(compilation_classpaths)
    {
        match item {
            ClasspathItem::Archive { index } => *index += pool_offset,
            ClasspathItem::Compilation { module, .. } => {
                *module = format!("{prefix}:{module}");
            }
        }
    }
    copied.source_roots = source_roots.into_iter().map(|(_, root)| root).collect();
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
    Ok(copied)
}

/// Hard-link `file` to the new path `target`, or copy it where the filesystem
/// can't link. An existing `target` may be a link to `file`, and copying over
/// it would empty both, so it's an error.
fn link(file: &Path, target: &Path) -> Result<()> {
    match std::fs::hard_link(file, target) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            Err(anyhow!(error).context(format!("linking {}", target.display())))
        }
        Err(_) => std::fs::copy(file, target)
            .map(drop)
            .with_context(|| format!("copying {}", file.display())),
    }
}

/// A module id as one path segment.
pub fn sanitize(id: &str) -> String {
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
