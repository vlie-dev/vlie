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
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, anyhow, bail, ensure};
use clap::Args;
use vlie_sync_dispatch::sync::{PROJECT_CONFIG_VERSION, SourceRootConfig};
use vlie_sync_dispatch::{ClasspathItem, ModuleConfig, ProjectConfig};

use vlie_bench_harness::record::Conditions;

/// Arguments of `cargo xtask bench workspace`.
#[derive(Args)]
pub(crate) struct WorkspaceBenchArgs {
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
pub(crate) fn run(args: &WorkspaceBenchArgs) -> Result<()> {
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
        eprintln!("Reusing the workspace at {}", out.display());
    } else {
        let files = assemble(&corpus, &out, args.files)?;
        eprintln!("Assembled {files} source files at {}", out.display());
    }
    if args.assemble_only {
        return Ok(());
    }

    let (binary, profile) = super::probe::benchmark_binary(&root)?;
    let mut conditions = Conditions::current(profile, Some(1), true);
    if args.runs > 1 {
        conditions.cache = "cold-then-warm".to_owned();
    }
    eprintln!("{}", conditions.describe());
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
    /// The files under each source root of each module, in the model's order.
    files: Vec<Vec<Vec<PathBuf>>>,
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
fn assemble(corpus: &Path, out: &Path, target: usize) -> Result<usize> {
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
    let per_copy: usize = templates.iter().map(Template::file_count).sum();
    if per_copy == 0 {
        bail!(
            "no synced corpus sources under {}; run `mise run corpus-prepare` first",
            corpus.display()
        );
    }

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
    for template in &templates {
        pool_offsets.push(combined.jar_pool.len());
        combined
            .jar_pool
            .extend(template.config.jar_pool.iter().cloned());
    }

    let mut files = 0;
    let mut round = 0;
    while files < target {
        for (template, &offset) in templates.iter().zip(&pool_offsets) {
            if files == target {
                break;
            }
            let prefix = format!("c{round}/{}", template.name);
            for (module, sources) in template.config.modules.iter().zip(&template.files) {
                let placement = Placement {
                    dest: &out.join(&prefix),
                    prefix: &prefix,
                    pool_offset: offset,
                    limit: target - files,
                };
                let (module, linked) = copy_module(module, sources, &placement)?;
                files += linked;
                combined.modules.push(module);
            }
        }
        round += 1;
    }

    vlie_sync_dispatch::write_project_config(out, &combined)
        .with_context(|| format!("writing workspace model under {}", out.display()))?;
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

/// `module` with `sources`, the files under each of its source roots, linked
/// as `placement` says and its ids prefixed, and the number of files linked.
fn copy_module(
    module: &ModuleConfig,
    sources: &[Vec<PathBuf>],
    placement: &Placement<'_>,
) -> Result<(ModuleConfig, usize)> {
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
            let target = to.join(relative);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            link(file, &target)?;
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
    Ok((copied, linked))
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

    fn source_files(root: &Path) -> Result<Vec<PathBuf>> {
        let mut files = Vec::new();
        for entry in walkdir::WalkDir::new(root).sort_by_file_name() {
            let entry = entry.with_context(|| format!("listing {}", root.display()))?;
            if entry.file_type().is_file()
                && entry
                    .path()
                    .extension()
                    .is_some_and(|x| x == "java" || x == "kt")
            {
                files.push(entry.into_path());
            }
        }
        Ok(files)
    }

    #[test]
    fn assembly_stops_at_the_requested_file_count() {
        let temp = tempfile::tempdir().unwrap();
        let corpus = temp.path().join("corpus");
        let project = corpus.join("project");
        let model = project.join(".vlie");
        std::fs::create_dir_all(&model).unwrap();
        let sources = project.join("src");
        std::fs::create_dir(&sources).unwrap();
        for (name, source) in [
            ("A.java", "class A {}"),
            ("B.kt", "class B"),
            ("C.java", "class C {}"),
            ("Ignored.java", "class Ignored {}"),
        ] {
            std::fs::write(sources.join(name), source).unwrap();
        }
        let config = serde_json::json!({
            "version": 3,
            "modules": [{
                "id": "main",
                "source_roots": [{
                    "path": "src", "kind": "main", "language": "java", "excludes": ["Ignored.java"]
                }],
                "compilations": [{"name": "main", "source_roots": ["src"], "scopes": []}]
            }]
        });
        std::fs::write(model.join("project.json"), config.to_string()).unwrap();

        let out = temp.path().join("out");
        assert_eq!(assemble(&corpus, &out, 5).unwrap(), 5);
        let assembled = source_files(&out).unwrap();
        assert_eq!(assembled.len(), 5);
        assert!(
            assembled
                .iter()
                .all(|file| file.file_name().is_some_and(|n| n != "Ignored.java"))
        );
        let combined = vlie_sync_dispatch::load_project_config(&out)
            .unwrap()
            .unwrap();
        for module in combined.modules {
            let root = &module.source_roots[0].path;
            assert!(Path::new(root).is_relative());
            assert!(out.join(root).is_dir());
            assert_eq!(module.compilations[0].source_roots, [root.as_str()]);
        }
        let session = vlied::Session::open(&out, None, Some(1), |_| {}).unwrap();
        assert_eq!(session.files().len(), 5);
    }

    /// An assembly cut short leaves links to the corpus sources and no model.
    /// Assembling over them again must not write through those links.
    #[test]
    fn assembling_over_a_partial_workspace_keeps_the_corpus_sources() {
        let temp = tempfile::tempdir().unwrap();
        let corpus = temp.path().join("corpus");
        let project = corpus.join("project");
        std::fs::create_dir_all(project.join(".vlie")).unwrap();
        std::fs::create_dir(project.join("src")).unwrap();
        let source = project.join("src/A.java");
        std::fs::write(&source, "class A {}").unwrap();
        let config = serde_json::json!({
            "version": 3,
            "modules": [{
                "id": "main",
                "source_roots": [{"path": "src", "kind": "main", "language": "java"}]
            }]
        });
        std::fs::write(project.join(".vlie/project.json"), config.to_string()).unwrap();
        let out = temp.path().join("out");
        assert_eq!(assemble(&corpus, &out, 1).unwrap(), 1);
        std::fs::remove_file(out.join(".vlie/project.json")).unwrap();

        let error = assemble(&corpus, &out, 1).unwrap_err();

        assert!(error.to_string().contains("out"), "{error:#}");
        assert_eq!(std::fs::read_to_string(&source).unwrap(), "class A {}");
    }

    #[test]
    fn a_module_id_becomes_one_path_segment() {
        assert_eq!(sanitize(":core:api"), "_core_api");
        assert_eq!(sanitize(""), "root");
    }

    #[test]
    fn run_rejects_zero_files_or_zero_runs() {
        let mut args = WorkspaceBenchArgs {
            files: 0,
            out: None,
            runs: 1,
            sample: 1,
            assemble_only: true,
        };
        assert!(run(&args).unwrap_err().to_string().contains("--files"));
        args.files = 1;
        args.runs = 0;
        assert!(run(&args).unwrap_err().to_string().contains("--runs"));
    }

    #[test]
    fn assemble_ignores_absent_source_root_when_present_root_has_files() {
        let temp = tempfile::tempdir().unwrap();
        let corpus = temp.path().join("corpus");
        let project = corpus.join("maven-lib");
        let model = project.join(".vlie");
        let main_src = project.join("src/main/java");
        std::fs::create_dir_all(&model).unwrap();
        std::fs::create_dir_all(&main_src).unwrap();
        std::fs::write(main_src.join("A.java"), "class A {}").unwrap();
        let config = serde_json::json!({
            "version": 3,
            "modules": [{
                "id": "main",
                "source_roots": [
                    {"path": "src/main/java", "kind": "main", "language": "java"},
                    {"path": "src/test/java", "kind": "test", "language": "java"}
                ],
                "compilations": [
                    {"name": "main", "source_roots": ["src/main/java"], "scopes": []},
                    {"name": "test", "source_roots": ["src/test/java"], "scopes": []}
                ]
            }]
        });
        std::fs::write(model.join("project.json"), config.to_string()).unwrap();

        let out = temp.path().join("out");
        assert_eq!(assemble(&corpus, &out, 1).unwrap(), 1);
        assert_eq!(source_files(&out).unwrap().len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn assemble_propagates_unreadable_source_root_error() {
        use std::os::unix::fs::PermissionsExt as _;

        let temp = tempfile::tempdir().unwrap();
        let corpus = temp.path().join("corpus");
        let project = corpus.join("broken");
        let model = project.join(".vlie");
        let blocked = project.join("src/main/java");
        std::fs::create_dir_all(&model).unwrap();
        std::fs::create_dir_all(&blocked).unwrap();
        std::fs::write(blocked.join("A.java"), "class A {}").unwrap();
        let config = serde_json::json!({
            "version": 3,
            "modules": [{
                "id": "main",
                "source_roots": [{"path": "src/main/java", "kind": "main", "language": "java"}],
                "compilations": [{"name": "main", "source_roots": ["src/main/java"], "scopes": []}]
            }]
        });
        std::fs::write(model.join("project.json"), config.to_string()).unwrap();

        std::fs::set_permissions(&blocked, std::fs::Permissions::from_mode(0o000)).unwrap();
        let out = temp.path().join("out");
        let result = assemble(&corpus, &out, 1);
        std::fs::set_permissions(&blocked, std::fs::Permissions::from_mode(0o755)).unwrap();

        let error = result.unwrap_err();
        assert!(format!("{error:#}").contains("src/main/java"), "{error:#}");
    }
}
