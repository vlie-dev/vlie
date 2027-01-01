// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask oracle --project`: compare whole synced projects with javac
//! (ADR-0416, SPC-0815 "Whole projects").
//!
//! Each module of a project's `.vlie/project.json` is compiled per
//! compilation, main and test, with the compilation's own classpath and the
//! classes of what it depends on, in module dependency order (REQ-9789).
//! javac's diagnostics and `vlie check`'s are then paired by file, line and
//! descriptor key through [`report::compare`] (REQ-9790), and a javac line no
//! Vlie diagnostic shares, whose keys all say the comparison couldn't see what
//! the build sees, is counted as `setup` (REQ-9791). Each project is compared
//! at javac's default lints and at `-Xlint:all` with every Vlie lint on
//! (REQ-9792).

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fmt::Write;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use rustc_hash::FxHashMap;
use serde::Serialize;
use vlie_fixtures::inferred_types::TypeRecord;
use vlie_sync_dispatch::{
    ClasspathItem, CompilationConfig, FailedBuild, ModuleConfig, ProjectConfig,
};

use super::check::{check_command, check_diagnostics};
use super::javac::{FullPathJavac, Printed, failure, key_of, level_of, write_argfile};
use super::keymap::KeyMap;
use super::parse::{Level, ToolDiagnostic};
use super::report::{self, FailedRun, KeyCounts, Report, Unplaced, count};

/// The javac keys of a diagnostic that says the comparison couldn't see what
/// the project's build sees: a class, package or module it lacks, or a source
/// file placed outside its module. A corpus project builds, so javac reports
/// these only when the comparison's setup differs from the build's.
const SETUP_KEYS: &[&str] = &[
    "compiler.err.cant.resolve",
    "compiler.err.cant.resolve.location",
    "compiler.err.cant.resolve.location.args",
    "compiler.err.cant.resolve.location.args.params",
    "compiler.err.doesnt.exist",
    "compiler.err.package.not.visible",
    "compiler.err.not.def.access.package.cant.access",
    "compiler.err.module.not.found",
    "compiler.err.package.clash.from.requires",
    "compiler.err.file.sb.on.source.or.patch.path.for.module",
    "compiler.err.static.imp.only.classes.and.interfaces",
    "compiler.err.cant.access",
    "compiler.err.class.public.should.be.in.file",
];

/// One of the two lint settings a project is compared at.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Setting {
    /// javac's default lints against Vlie's defaults.
    Default,
    /// `-Xlint:all` against Vlie with every lint on.
    All,
}

impl Setting {
    fn name(self) -> &'static str {
        match self {
            Setting::Default => "default",
            Setting::All => "all",
        }
    }
}

/// One planned javac run: a compilation of one module.
#[derive(Debug, PartialEq, Eq)]
pub struct Run {
    /// `<module>:<compilation>`, as the report names it.
    pub name: String,
    pub sources: Vec<PathBuf>,
    /// Every archive and class directory the run compiles against; a
    /// modular run puts the ones its descriptor requires on the module path
    /// and the rest on the class path.
    pub path: Vec<PathBuf>,
    /// The module path the build passes javac itself, each class directory
    /// a compilation of the project writes read as the classes the run of
    /// that compilation wrote (REQ-9789).
    pub module_path: Vec<PathBuf>,
    /// The build's processor path and Lombok's processors on it, when the
    /// build runs Lombok for the compilation, which rewrites the trees javac
    /// then judges (ADR-0616).
    pub lombok: Option<Lombok>,
    /// Whether the sources hold the module's `module-info.java`, so they
    /// compile as that module.
    pub modular: bool,
    /// Where the run writes its classes, which a later run reads.
    pub out: PathBuf,
    /// The Java level the compilation compiles at, when the model names
    /// one, and whether the build passes it as `--release` or as a source
    /// and target level. A level the reference javac doesn't accept is
    /// moved to the nearest one it does (REQ-9808).
    pub level: Option<(u32, bool)>,
    /// The level the model names, when it is outside what the reference
    /// javac accepts and `level` holds the nearest one instead.
    pub requested_level: Option<u32>,
    /// The build's own module-system and preview flags for the run, from
    /// the module's recorded compiler arguments (REQ-9789).
    pub flags: Vec<String>,
    /// The id of the build module the compilation belongs to, which a
    /// diagnostic javac reports with no position belongs to (REQ-7066).
    pub module: String,
    /// The home of the JDK the build compiles it with, when its toolchain
    /// names one (REQ-9985).
    pub jdk: Option<PathBuf>,
    /// Whether the build passes `-Werror`, which the run leaves out because
    /// it would stop javac before it writes the classes a later run reads.
    pub werror: bool,
}

/// The processor path a build runs Lombok from, and the processors Lombok's
/// archive declares there.
#[derive(Debug, PartialEq, Eq)]
pub struct Lombok {
    pub path: Vec<PathBuf>,
    pub processors: Vec<String>,
}

/// The processor Lombok's archive declares first, which names the archive
/// as Lombok's whatever its file is called.
pub const LOMBOK_PROCESSOR: &str = "lombok.launch.AnnotationProcessorHider$AnnotationProcessor";

/// The service a processor provides.
pub const PROCESSOR_SERVICE: &str = "javax.annotation.processing.Processor";

/// The directory a build module lives in under `project`.
fn module_dir(project: &Path, module: &ModuleConfig) -> PathBuf {
    vlie_core::join_path(project, Path::new(module.path.as_deref().unwrap_or("")))
}

/// The processor path `javac`'s options give, as Vlie reads them, and
/// Lombok's processors on it, when an entry of it declares Lombok's
/// processor; `None` otherwise.
pub fn lombok_of(javac: &vlie_salsa::JavacOptions) -> Option<Lombok> {
    let path = javac.processor_path.clone()?;
    let processors = path.iter().find_map(|entry| {
        let providers = vlie_library_index::archive_service_providers(entry, PROCESSOR_SERVICE);
        providers
            .iter()
            .any(|p| p == LOMBOK_PROCESSOR)
            .then(|| providers.iter().map(|p| p.to_string()).collect::<Vec<_>>())
    })?;
    Some(Lombok { path, processors })
}

/// How a run compiles against its build's JDK when that JDK isn't the
/// reference javac's own (REQ-7063).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Platform {
    /// The reference javac's own platform classes: no toolchain, a toolchain
    /// of the reference JDK, or a `--release`, which its `ct.sym` serves.
    Own,
    /// The reference javac with `--system` naming the toolchain JDK, whose
    /// classes the build compiles against.
    System(PathBuf),
    /// The toolchain JDK's own javac, because the reference javac refuses
    /// the compilation outright: preview features at an older release,
    /// which javac enables only at its own (`preview.not.latest`).
    Javac(PathBuf),
}

impl Run {
    /// How the run compiles against its build's JDK, given the reference
    /// JDK `reference` and the levels its javac accepts.
    pub fn platform(&self, reference: &Path, levels: Levels) -> Platform {
        let Some(jdk) = self.jdk.as_deref().filter(|j| j.join("bin").is_dir()) else {
            return Platform::Own;
        };
        let same = |a: &Path, b: &Path| match (fs::canonicalize(a), fs::canonicalize(b)) {
            (Ok(a), Ok(b)) => a == b,
            _ => a == b,
        };
        if same(jdk, reference) || vlie_runtime::jdk_feature_version(jdk) == Some(levels.max) {
            return Platform::Own;
        }
        let level = self.requested_level.or(self.level.map(|(l, _)| l));
        let preview = self.flags.iter().any(|f| f == "--enable-preview");
        if preview && level.is_some_and(|l| l < levels.max) {
            return Platform::Javac(jdk.to_path_buf());
        }
        match self.level {
            Some((_, true)) => Platform::Own,
            // javac takes `--system` only for a target of 9 or later
            // (`option.not.allowed.with.target`), and a JDK 9 or later has
            // no `rt.jar` a boot class path could name, so an older target
            // keeps the reference platform.
            Some((level, false)) if level < 9 => Platform::Own,
            _ => Platform::System(jdk.to_path_buf()),
        }
    }
}

/// The Java levels a javac accepts for `-source`, `-target` and `--release`.
///
/// javac 25 rejects a level above its own feature version (`release version
/// 26 not supported`) and one below `Source.MIN`, 8 (`release version 7 not
/// supported`), and exits with `CMDERR` before it reads a source file.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Levels {
    pub min: u32,
    pub max: u32,
}

impl Levels {
    /// The levels of the javac whose version is `version`, such as `25.0.5`.
    pub fn of_version(version: &str) -> Option<Self> {
        let max = version.split(['.', '+', '-']).next()?.parse().ok()?;
        Some(Levels { min: 8, max })
    }

    fn clamp(self, level: u32) -> u32 {
        level.clamp(self.min, self.max)
    }
}

/// The javac runs that compile `config`'s modules, in an order where every
/// run comes after the runs whose classes it reads, each at a level within
/// `levels`.
pub fn plan(config: &ProjectConfig, project: &Path, classes: &Path, levels: Levels) -> Vec<Run> {
    let graph = Graph::new(config, project);
    let out_dir = |module: &str, compilation: &str| {
        classes
            .join(file_name_of(module))
            .join(file_name_of(&format!(":{compilation}")))
    };
    let mut runs = Vec::new();
    // The compilations a run compiles, each before any run that reads its
    // classes.
    let mut ran: BTreeSet<Node> = BTreeSet::new();
    for node in graph.order() {
        let (module, compilation) = graph.compilation(node);
        let sources = java_sources(module, compilation, project);
        if sources.is_empty() {
            continue;
        }
        let level = java_level(module, compilation);
        let requested_level = level.map(|(v, _)| v).filter(|&v| levels.clamp(v) != v);
        let level = level.map(|(v, release)| (levels.clamp(v), release));
        let modular = sources.iter().any(|s| is_descriptor(s));
        // A compilation's classes on the path: the run's own output for
        // them, then the classes other compilers wrote for it (REQ-7064).
        // A compilation only its toolchain's javac compiles is read as the
        // build left it, because the build may rewrite those classes, as
        // elasticsearch strips the preview flag from the class files of its
        // preview compilations, and the toolchain javac's flagged classes
        // are ones the reference javac refuses to read (REQ-7063).
        let classes_of = |(m, c): Node| -> Vec<PathBuf> {
            let target = &graph.compilations[m][c];
            let built = target
                .java_output
                .as_ref()
                .map(PathBuf::from)
                .filter(|dir| {
                    dir.is_dir() && refused_by_reference(graph.modules[m], target, levels)
                });
            // A compilation with no Java source has no run, so no directory
            // of the run's classes: byte-buddy's repackaging module, whose
            // directory javac would report as a missing path element.
            built
                .or_else(|| {
                    ran.contains(&(m, c))
                        .then(|| out_dir(&graph.modules[m].id, &target.name))
                })
                .into_iter()
                .chain(foreign_outputs(target))
                .collect()
        };
        let mut path: Vec<PathBuf> = foreign_outputs(compilation).collect();
        if compilation.classpath.is_empty() {
            path.extend(
                module
                    .compilation_archives(config, compilation)
                    .into_iter()
                    .filter(|p| p.exists()),
            );
            for read in graph.reads(node) {
                path.extend(classes_of(read));
            }
        } else {
            // The build's own order, which decides which of two copies of a
            // class javac reads (REQ-7065).
            for item in &compilation.classpath {
                match item {
                    ClasspathItem::Archive { index } => path.extend(
                        config
                            .jar_pool
                            .get(*index)
                            .map(|d| PathBuf::from(&d.path))
                            .filter(|p| p.exists()),
                    ),
                    ClasspathItem::Compilation {
                        module: m,
                        compilation: c,
                    } => path.extend(graph.find(m, c).into_iter().flat_map(classes_of)),
                }
            }
        }
        let args = compiler_args(module, compilation);
        let dir = module_dir(project, module);
        let mut javac = vlie_salsa::JavacOptions::parse(args);
        javac.resolve_paths(&dir);
        // The build's own module path, as elasticsearch passes its plugins'
        // project dependencies: a class directory of a compilation is the
        // classes the run of that compilation writes, and an entry no
        // compilation writes is taken as the build names it.
        let mut module_path: Vec<PathBuf> = Vec::new();
        for entry in javac.module_path.iter().cloned() {
            match graph.output_owner(&entry) {
                Some(owner) if owner != node => module_path.extend(classes_of(owner)),
                Some(_) => {}
                None if entry.exists() => module_path.push(entry),
                None => {}
            }
        }
        let mut seen = BTreeSet::new();
        module_path.retain(|p| seen.insert(p.clone()));
        path.retain(|p| seen.insert(p.clone()));
        // A test tree's descriptor-less sources meet the main tree's classes
        // on the class path, where javac ignores its `module-info.class`;
        // only the tree holding the descriptor is a module.
        let sources = if modular {
            sources
        } else {
            sources.into_iter().filter(|s| !is_descriptor(s)).collect()
        };
        runs.push(Run {
            name: format!("{}:{}", module.id, compilation.name),
            sources,
            path,
            module_path,
            lombok: lombok_of(&javac),
            modular,
            out: out_dir(&module.id, &compilation.name),
            level,
            requested_level,
            flags: build_flags(args, modular, &dir),
            module: module.id.clone(),
            jdk: compilation.java_home.as_ref().map(PathBuf::from),
            werror: javac.werror,
        });
        ran.insert(node);
    }
    runs
}

/// The directory or file name of a build module or run called `name`, which no
/// other one shares: a character a path can't hold is written as its code. The
/// `:` a module id starts with is left out.
fn file_name_of(name: &str) -> String {
    let (mut file, rest) = match name.strip_prefix(':') {
        Some(rest) if !rest.is_empty() => (String::new(), rest),
        _ => ("%-".to_string(), name),
    };
    for c in rest.chars() {
        if matches!(c, '%' | ':' | '/' | '\\') {
            write!(file, "%{:02X}", u32::from(c)).ok();
        } else {
            file.push(c);
        }
    }
    file
}

/// The Java level the model names for `compilation`, its own before its
/// module's, and whether the build passes it as `--release`.
fn java_level(module: &ModuleConfig, compilation: &CompilationConfig) -> Option<(u32, bool)> {
    let compiler = module.compiler.as_ref();
    compilation
        .java_release
        .map(|r| (r, true))
        .or(compilation.java_source.map(|s| (s, false)))
        .or(compiler.and_then(|c| c.java_release).map(|r| (r, true)))
        .or(compiler
            .and_then(|c| c.java_source.or(c.java_target))
            .map(|s| (s, false)))
        .map(|(level, release)| (u32::from(level), release))
}

/// Whether the reference javac refuses `compilation` outright, so only its
/// toolchain's javac compiles it: preview features at a level below the
/// reference's own, with a toolchain of that older release.
fn refused_by_reference(
    module: &ModuleConfig,
    compilation: &CompilationConfig,
    levels: Levels,
) -> bool {
    let toolchain = compilation
        .java_home
        .as_deref()
        .map(Path::new)
        .and_then(vlie_runtime::jdk_feature_version);
    let args = compiler_args(module, compilation);
    toolchain.is_some_and(|t| t != levels.max)
        && args.iter().any(|a| a == "--enable-preview")
        && java_level(module, compilation).is_some_and(|(level, _)| level < levels.max)
}

/// The arguments the build passes javac for `compilation`: its own where
/// the sync recorded them per compilation, else its module's.
fn compiler_args<'a>(module: &'a ModuleConfig, compilation: &'a CompilationConfig) -> &'a [String] {
    compilation
        .java_compiler_args
        .as_deref()
        .or(module
            .compiler
            .as_ref()
            .map(|c| c.java_compiler_args.as_slice()))
        .unwrap_or_default()
}

/// The class directories compilers other than javac write for
/// `compilation`, which the build's javac reads beside its own output.
fn foreign_outputs(compilation: &CompilationConfig) -> impl Iterator<Item = PathBuf> + '_ {
    compilation
        .other_outputs
        .iter()
        .filter(|o| o.compiler != "javac")
        .map(|o| PathBuf::from(&o.path))
        .filter(|p| p.is_dir())
}

/// A compilation, as the index of its module and its index there.
pub type Node = (usize, usize);

/// Every compilation of a project, with the compilations each one compiles
/// against.
pub struct Graph<'a> {
    modules: Vec<&'a ModuleConfig>,
    /// The index of each module, by its id.
    index: FxHashMap<&'a str, usize>,
    compilations: Vec<Vec<CompilationConfig>>,
    /// The compilations each node reads directly: its module's `depends_on`,
    /// and each module dependency whose scope the compilation takes, at the
    /// compilation the edge names, `main` when it names none.
    edges: FxHashMap<Node, Vec<Node>>,
    /// The compilation whose javac writes each class directory, by the
    /// directory the model records as its output.
    outputs: FxHashMap<PathBuf, Node>,
}

impl<'a> Graph<'a> {
    /// Resolve a compilation graph node to the corresponding build inputs.
    pub fn compilation(&self, node: Node) -> (&ModuleConfig, &CompilationConfig) {
        (self.modules[node.0], &self.compilations[node.0][node.1])
    }

    pub fn new(config: &'a ProjectConfig, project: &Path) -> Self {
        let modules: Vec<&ModuleConfig> = config.modules.iter().collect();
        let compilations: Vec<Vec<CompilationConfig>> =
            modules.iter().map(|m| m.effective_compilations()).collect();
        let outputs: FxHashMap<PathBuf, Node> = compilations
            .iter()
            .enumerate()
            .flat_map(|(m, cs)| {
                let dir = module_dir(project, modules[m]);
                cs.iter().enumerate().filter_map(move |(c, compilation)| {
                    let out =
                        vlie_core::join_path(&dir, Path::new(compilation.java_output.as_ref()?));
                    Some((vlie_sync_dispatch::normalize_path(&out), (m, c)))
                })
            })
            .collect();
        let index: FxHashMap<&'a str, usize> = modules
            .iter()
            .enumerate()
            .map(|(i, m)| (m.id.as_str(), i))
            .collect();
        let find = |m: usize, name: &str| compilations[m].iter().position(|c| c.name == name);
        let mut edges: FxHashMap<Node, Vec<Node>> = FxHashMap::default();
        for (m, module) in modules.iter().enumerate() {
            for (c, compilation) in compilations[m].iter().enumerate() {
                let mut reads: Vec<Node> = compilation
                    .depends_on
                    .iter()
                    .filter_map(|name| find(m, name).map(|i| (m, i)))
                    .collect();
                // An ordered classpath names every compilation it reads.
                for item in &compilation.classpath {
                    if let ClasspathItem::Compilation {
                        module: id,
                        compilation: name,
                    } = item
                        && let Some(&d) = index.get(id.as_str())
                        && let Some(i) = find(d, name)
                        && (d, i) != (m, c)
                        && !reads.contains(&(d, i))
                    {
                        reads.push((d, i));
                    }
                }
                // So does the module path the build passes.
                let mut javac = vlie_salsa::JavacOptions::parse(compiler_args(module, compilation));
                javac.resolve_paths(&module_dir(project, module));
                for entry in &javac.module_path {
                    if let Some(&owner) = outputs.get(&vlie_sync_dispatch::normalize_path(entry))
                        && owner != (m, c)
                        && !reads.contains(&owner)
                    {
                        reads.push(owner);
                    }
                }
                for dep in &module.module_deps {
                    if !compilation.scopes.contains(&dep.scope) {
                        continue;
                    }
                    let Some(&d) = index.get(dep.id.as_str()) else {
                        continue;
                    };
                    let name = dep.compilation.as_deref().unwrap_or("main");
                    if let Some(i) = find(d, name)
                        && (d, i) != (m, c)
                        && !reads.contains(&(d, i))
                    {
                        reads.push((d, i));
                    }
                }
                edges.insert((m, c), reads);
            }
        }
        Graph {
            modules,
            index,
            compilations,
            edges,
            outputs,
        }
    }

    /// The compilation whose javac writes the class directory `dir`.
    fn output_owner(&self, dir: &Path) -> Option<Node> {
        self.outputs
            .get(&vlie_sync_dispatch::normalize_path(dir))
            .copied()
    }

    /// The compilation `name` of module `id`, if the model has it.
    pub fn find(&self, id: &str, name: &str) -> Option<Node> {
        let m = *self.index.get(id)?;
        let c = self.compilations[m].iter().position(|c| c.name == name)?;
        Some((m, c))
    }

    /// Every compilation, each after the ones it reads. A cycle, which a
    /// build can't compile, is broken where the walk meets it again.
    pub fn order(&self) -> Vec<Node> {
        fn place(graph: &Graph<'_>, node: Node, placed: &mut BTreeSet<Node>, out: &mut Vec<Node>) {
            if !placed.insert(node) {
                return;
            }
            for &next in &graph.edges[&node] {
                place(graph, next, placed, out);
            }
            out.push(node);
        }
        let mut placed = BTreeSet::new();
        let mut out = Vec::new();
        for (m, cs) in self.compilations.iter().enumerate() {
            for c in 0..cs.len() {
                place(self, (m, c), &mut placed, &mut out);
            }
        }
        out
    }

    /// The compilations whose classes `node` compiles against: what it reads,
    /// and transitively what those read, since a dependency's own
    /// dependencies are on the build's classpath too when a model lists only
    /// direct edges.
    pub fn reads(&self, node: Node) -> Vec<Node> {
        let mut seen: BTreeSet<Node> = BTreeSet::from([node]);
        let mut out = Vec::new();
        let mut queue: std::collections::VecDeque<Node> =
            self.edges[&node].iter().copied().collect();
        while let Some(next) = queue.pop_front() {
            if seen.insert(next) {
                out.push(next);
                queue.extend(self.edges[&next].iter().copied());
            }
        }
        out
    }
}

/// The Java files under `compilation`'s Java source roots, sorted.
pub fn java_sources(
    module: &ModuleConfig,
    compilation: &CompilationConfig,
    project: &Path,
) -> Vec<PathBuf> {
    let java_roots: Vec<(PathBuf, &vlie_sync_dispatch::sync::SourceRootConfig)> = module
        .source_roots
        .iter()
        .filter(|r| compilation.source_roots.contains(&r.path))
        .filter(|r| r.language.as_deref().is_none_or(|l| l == "java"))
        .map(|r| {
            let p = PathBuf::from(&r.path);
            (if p.is_absolute() { p } else { project.join(p) }, r)
        })
        .collect();
    // A file the compilation's filter leaves out, or else its root's
    // excludes name, is one the build's compiler skips (REQ-9903).
    let mut files: Vec<PathBuf> = java_roots
        .iter()
        .flat_map(|(root, config)| {
            let filter = compilation.filter_for(config);
            walkdir::WalkDir::new(root)
                .into_iter()
                .filter_map(Result::ok)
                .filter(|e| e.file_type().is_file())
                .map(|e| e.path().to_path_buf())
                .filter(|p| p.extension().is_some_and(|x| x == "java"))
                .filter(move |p| {
                    p.strip_prefix(root)
                        .map_or(true, |relative| filter.admits(relative))
                })
        })
        .collect();
    files.sort();
    files.dedup();
    files
}

pub fn is_descriptor(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n == "module-info.java")
}

/// The javac arguments of `run` at `setting`, with `run.path` split into the
/// module path and the class path by [`split_module_path`].
pub fn javac_args(run: &Run, setting: Setting, platform: &Platform, argfile: &Path) -> Vec<String> {
    let mut args: Vec<String> = [
        "-XDrawDiagnostics",
        "-Xmaxerrs",
        "1000000",
        "-Xmaxwarns",
        "1000000",
        "-proc:none",
        "-implicit:none",
        // Errors still let flow analysis run, so its errors are reported
        // too; a run with none generates its classes, which a later run
        // compiles against.
        "-XDshould-stop.ifError=FLOW",
        "-encoding",
        "UTF-8",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    // A build that runs Lombok has javac judge the trees Lombok rewrote, so
    // the run does too; its other processors only add files no comparison
    // reads, and stay off (ADR-0616).
    if let Some(lombok) = &run.lombok {
        args.retain(|a| a != "-proc:none");
        args.extend([
            "-proc:full".to_string(),
            "-processorpath".to_string(),
            std::env::join_paths(&lombok.path)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            "-processor".to_string(),
            lombok.processors.join(","),
        ]);
    }
    // At `-Xlint:all` the run turns every category on whatever the build
    // turns off, as Vlie's all-lints configuration does.
    args.extend(
        run.flags
            .iter()
            .filter(|f| setting == Setting::Default || !is_lint_flag(f))
            .cloned(),
    );
    // The build's own javac compiles at the level the model names, which
    // only the reference javac couldn't take.
    let level = match (platform, run.requested_level, run.level) {
        (Platform::Javac(_), Some(requested), Some((_, release))) => Some((requested, release)),
        _ => run.level,
    };
    if let Platform::System(home) = platform {
        args.push("--system".into());
        args.push(home.display().to_string());
    }
    match level {
        Some((release, true)) => {
            args.push("--release".into());
            args.push(release.to_string());
        }
        Some((level, false)) => {
            for flag in ["-source", "-target"] {
                args.push(flag.into());
                args.push(level.to_string());
            }
        }
        None => {}
    }
    if setting == Setting::All {
        args.push("-Xlint:all".into());
    }
    let descriptor = run.sources.iter().find(|s| is_descriptor(s));
    let (split, mut classes) = match descriptor {
        Some(descriptor) if run.modular => split_module_path(descriptor, &run.flags, &run.path),
        _ => (Vec::new(), run.path.clone()),
    };
    // The build's own module path comes first, and what the descriptor
    // needs from the class path joins it.
    let mut modules = run.module_path.clone();
    modules.extend(split.into_iter().filter(|p| !run.module_path.contains(p)));
    classes.retain(|p| !modules.contains(p));
    // A test tree whose descriptor declares its main tree's module compiles
    // as that module, with the main classes patched in, as the build does.
    if let Some(name) = descriptor
        .filter(|_| run.modular)
        .and_then(|d| fs::read_to_string(d).ok())
        .and_then(|text| source_module_name(&text))
    {
        let is_own =
            |p: &PathBuf| p.is_dir() && entry_module(p).is_some_and(|m| m.name == name.as_str());
        let own: Vec<PathBuf> = modules
            .iter()
            .chain(&classes)
            .filter(|p| is_own(p))
            .cloned()
            .collect();
        modules.retain(|p| !is_own(p));
        classes.retain(|p| !is_own(p));
        if !own.is_empty() {
            // javac takes one `--patch-module` per module
            // (`repeated.value.for.patch.module`), so the run's own patch of
            // its module replaces the build's, which names the build's
            // directories, and holds every directory at once.
            remove_patch_of(&mut args, &name);
            args.push("--patch-module".into());
            args.push(format!(
                "{name}={}",
                std::env::join_paths(&own)
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default()
            ));
        }
    }
    let join = |paths: &[PathBuf]| {
        std::env::join_paths(paths)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    if !modules.is_empty() {
        args.push("--module-path".into());
        args.push(join(&modules));
    }
    if !classes.is_empty() {
        args.push("-classpath".into());
        args.push(join(&classes));
    }
    args.push("-d".into());
    args.push(run.out.display().to_string());
    args.push(format!("@{}", argfile.display()));
    args
}

/// `path` split into the module path and the class path of a compilation
/// whose descriptor is `descriptor`: the module path holds the modules the
/// descriptor requires, and the `requires` of each explicit module among
/// them, `static` ones included because javac resolves them when it compiles
/// against the module, transitively. Every other
/// entry stays on the class path, because javac resolves every automatic
/// module on the module path once it resolves one, and two unrelated
/// automatic modules holding one package then clash.
/// The modules `--add-modules` in `flags` names are roots too.
fn split_module_path(
    descriptor: &Path,
    flags: &[String],
    path: &[PathBuf],
) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let modules: Vec<Option<vlie_binary_archives::JarModule>> =
        path.iter().map(|p| entry_module(p)).collect();
    let mut wanted: Vec<String> = fs::read_to_string(descriptor)
        .map(|text| source_requires(&text))
        .unwrap_or_default();
    wanted.extend(added_modules(flags));
    let mut on_module_path = vec![false; path.len()];
    let mut seen: BTreeSet<String> = BTreeSet::new();
    while let Some(name) = wanted.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let Some(index) = modules
            .iter()
            .position(|m| m.as_ref().is_some_and(|m| m.name == name.as_str()))
        else {
            continue;
        };
        on_module_path[index] = true;
        if let Some(d) = modules[index].as_ref().and_then(|m| m.descriptor.as_ref()) {
            wanted.extend(d.requires.iter().map(|r| r.name.to_string()));
        }
    }
    let (mut modules_out, mut classes_out) = (Vec::new(), Vec::new());
    for (entry, on) in path.iter().zip(on_module_path) {
        if on {
            modules_out.push(entry.clone());
        } else {
            classes_out.push(entry.clone());
        }
    }
    (modules_out, classes_out)
}

/// Removes from `args` each `--patch-module` of module `name`, in either of
/// javac's spellings.
fn remove_patch_of(args: &mut Vec<String>, name: &str) {
    let prefix = format!("{name}=");
    let mut kept = Vec::with_capacity(args.len());
    let mut words = std::mem::take(args).into_iter();
    while let Some(word) = words.next() {
        if word == "--patch-module" {
            match words.next() {
                Some(value) if value.starts_with(&prefix) => {}
                Some(value) => kept.extend([word, value]),
                None => kept.push(word),
            }
        } else if !word
            .strip_prefix("--patch-module=")
            .is_some_and(|v| v.starts_with(&prefix))
        {
            kept.push(word);
        }
    }
    *args = kept;
}

/// Resolves each path in a `--patch-module` value (`<module>=<path>[:<path>]*`)
/// against `module_dir`.
fn resolve_patch_module_value(value: &str, module_dir: &Path) -> String {
    let Some((module, paths)) = value.split_once('=') else {
        return value.to_string();
    };
    let resolved: Vec<PathBuf> = std::env::split_paths(paths)
        .map(|p| vlie_core::join_path(module_dir, &p))
        .collect();
    let joined = std::env::join_paths(&resolved)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| paths.to_string());
    format!("{module}={joined}")
}

/// The flags of the module's recorded compiler arguments that change what
/// javac compiles against or accepts: `--enable-preview`, `--add-exports` and
/// `--add-modules` for every run, as `--add-exports` to `ALL-UNNAMED` serves
/// class-path code, and `--add-reads` and `--limit-modules` for a modular one,
/// with their values, the build's `-Xlint` and `-Xdoclint` options and
/// `-nowarn`, which Vlie honors too (ADR-0670, ADR-0675), and last the
/// `-Xdiags:` form the build's javac gives its
/// method resolution errors in (`super::diagnostics_form`). Relative paths in
/// `--patch-module` values are resolved against `module_dir`. The rest, such
/// as `-Werror` and compiler plugins, would change what the comparison
/// measures.
pub fn build_flags(args: &[String], modular: bool, module_dir: &Path) -> Vec<String> {
    // `--patch-module` reaches every run, because a build patches a system
    // module for class-path code too, as elasticsearch patches `java.base`
    // with a stub of the foreign memory API to compile it at release 21.
    const EVERY_RUN: &[&str] = &["--add-exports", "--add-modules", "--patch-module"];
    const MODULAR: &[&str] = &["--add-reads", "--limit-modules"];
    let takes = |flag: &str| EVERY_RUN.contains(&flag) || (modular && MODULAR.contains(&flag));
    let mut flags = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value)),
            _ => (arg.as_str(), None),
        };
        if arg == "--enable-preview" || is_lint_flag(arg) {
            flags.push(arg.clone());
        } else if takes(name) {
            if name == "--patch-module" {
                match inline {
                    Some(value) => flags.push(format!(
                        "--patch-module={}",
                        resolve_patch_module_value(value, module_dir)
                    )),
                    None => {
                        flags.push(arg.clone());
                        if let Some(value) = args.get(i + 1) {
                            flags.push(resolve_patch_module_value(value, module_dir));
                            i += 1;
                        }
                    }
                }
            } else {
                flags.push(arg.clone());
                if inline.is_none()
                    && let Some(value) = args.get(i + 1)
                {
                    flags.push(value.clone());
                    i += 1;
                }
            }
        }
        i += 1;
    }
    // The run passes `-XDrawDiagnostics` to print parseable keys, which
    // alone turns the compact form off, while a Maven or Gradle build passes
    // neither it nor `-Xdiags:` and gets the compact form.
    flags.push(super::diagnostics_form(args).to_string());
    flags
}

/// Whether `arg` is one of javac's `-Xlint` or `-Xdoclint` options or
/// `-nowarn`, which a run at javac's default lints takes from the build, as
/// Vlie reads them from the model (ADR-0670, ADR-0675), and a run at
/// `-Xlint:all` leaves out.
fn is_lint_flag(arg: &str) -> bool {
    arg == "-Xlint"
        || arg.starts_with("-Xlint:")
        || arg == "-nowarn"
        || arg == "-Xdoclint"
        || arg.starts_with("-Xdoclint:")
}

/// The module names the `--add-modules` flags in `flags` add.
pub fn added_modules(flags: &[String]) -> Vec<String> {
    let mut names = Vec::new();
    for (i, flag) in flags.iter().enumerate() {
        let value = match flag.strip_prefix("--add-modules") {
            Some("") => flags.get(i + 1).map(String::as_str),
            Some(rest) => rest.strip_prefix('='),
            None => None,
        };
        names.extend(
            value
                .into_iter()
                .flat_map(|v| v.split(','))
                .map(str::to_string),
        );
    }
    names
}

/// The module a class path entry is: a jar's explicit or automatic module,
/// or a class directory's `module-info.class`. A directory without one is
/// no module, because javac names no automatic module for a directory.
fn entry_module(entry: &Path) -> Option<vlie_binary_archives::JarModule> {
    if entry.is_dir() {
        let bytes = fs::read(entry.join("module-info.class")).ok()?;
        let descriptor = vlie_binary_archives::module_descriptor_from_class_bytes(&bytes)?;
        return Some(vlie_binary_archives::JarModule {
            name: descriptor.name.clone(),
            descriptor: Some(descriptor),
        });
    }
    vlie_binary_archives::archive_module(entry)
}

/// A `module-info.java`'s text with its comments removed.
fn descriptor_code(text: &str) -> String {
    let mut code = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("//") {
            rest = after.find('\n').map_or("", |i| &after[i..]);
        } else if let Some(after) = rest.strip_prefix("/*") {
            rest = after.find("*/").map_or("", |i| &after[i + 2..]);
            code.push(' ');
        } else {
            let c = rest.chars().next().unwrap_or(' ');
            code.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    code
}

/// The name a `module-info.java` declares, the word after `module`.
pub fn source_module_name(text: &str) -> Option<String> {
    let code = descriptor_code(text);
    let mut words = code.split(|c: char| c.is_whitespace() || c == '{');
    words.position(|w| w == "module")?;
    words.find(|w| !w.is_empty()).map(str::to_string)
}

/// The module names a `module-info.java`'s `requires` directives name,
/// `static` and `transitive` ones included.
pub fn source_requires(text: &str) -> Vec<String> {
    descriptor_code(text)
        .split(';')
        .filter_map(|directive| {
            let mut words = directive.split_whitespace();
            words.position(|w| w == "requires")?;
            words
                .find(|w| *w != "static" && *w != "transitive")
                .map(str::to_string)
        })
        .collect()
}

/// What one javac run printed, read.
#[derive(Default)]
pub struct JavacOutput {
    /// Its diagnostics on the run's sources, each naming its file by its full
    /// path.
    pub diagnostics: Vec<ToolDiagnostic>,
    /// Inferred source types attributed by the same compilation.
    pub types: Vec<TypeRecord>,
    /// Its diagnostics that name no file.
    pub unattributed: Vec<String>,
    /// The level and key of each diagnostic that names a class file or a
    /// source the run doesn't compile.
    pub elsewhere: Vec<(Level, String)>,
    /// Why the run holds no verdict, a line a reason ([`failure`]).
    pub failure: Option<Vec<String>>,
}

impl JavacOutput {
    /// Reads what a run of `sources` that ended with `code` printed.
    pub fn read(code: Option<i32>, text: &str, sources: &[PathBuf]) -> Self {
        let sources: BTreeSet<&Path> = sources.iter().map(PathBuf::as_path).collect();
        let printed = Printed::read(text);
        let mut elsewhere = printed.of_class_files;
        let mut diagnostics = printed.placed;
        diagnostics.retain(|d| {
            let of_run = sources.contains(Path::new(&d.file));
            if !of_run {
                elsewhere.push((d.level, d.key.clone()));
            }
            of_run
        });
        Self {
            diagnostics,
            types: Vec::new(),
            unattributed: printed.unattributed,
            elsewhere,
            failure: failure(code, text),
        }
    }
}

/// The compilers of the comparison's runs.
struct Javacs {
    /// The launcher of each JDK's javac that ran, by the javac.
    launchers: FxHashMap<PathBuf, FullPathJavac>,
    /// Where the launchers are compiled.
    dir: tempfile::TempDir,
}

impl Javacs {
    fn new() -> Result<Self> {
        Ok(Self {
            launchers: FxHashMap::default(),
            dir: tempfile::tempdir().context("creating the launchers' directory")?,
        })
    }

    /// The command that runs `javac`, whose launcher is built once.
    fn command(&mut self, javac: &Path) -> Result<Command> {
        if let Some(launcher) = self.launchers.get(javac) {
            return Ok(launcher.command());
        }
        let classes = self.dir.path().join(self.launchers.len().to_string());
        let launcher = FullPathJavac::build(javac, classes)?;
        let command = launcher.command();
        self.launchers.insert(javac.to_path_buf(), launcher);
        Ok(command)
    }
}

/// The directories one comparison of a project writes in.
struct Dirs<'a> {
    /// Files that are deleted when the comparison ends.
    scratch: &'a Path,
    /// javac's whole output, a file a run.
    logs: &'a Path,
}

/// The diagnostics javac reports for `run`, each naming its file by the full
/// path javac read it from (REQ-9949). javac's whole output is kept as
/// `<run>.log` in the log directory, because the report keeps only keys and a
/// setup line is read by the symbol javac names.
fn run_javac(
    javacs: &mut Javacs,
    javac: &Path,
    run: &Run,
    setting: Setting,
    platform: &Platform,
    dirs: &Dirs<'_>,
) -> Result<JavacOutput> {
    fs::create_dir_all(&run.out).with_context(|| format!("creating {}", run.out.display()))?;
    let file_name = file_name_of(&run.name);
    let argfile = dirs.scratch.join(format!("{file_name}.files"));
    write_argfile(&argfile, &run.sources)?;
    let mut args = javac_args(run, setting, platform, &argfile);
    let output = javacs
        .command(javac)?
        .args(&args)
        .output()
        .with_context(|| format!("running {}", javac.display()))?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    let mut read = JavacOutput::read(output.status.code(), &text, &run.sources);
    let mut logged = text;
    // javac swallows an exception it throws after reporting an error and
    // exits with `ABNORMAL` (`Main.compile`), unless `-XDdev` is set; the
    // run again with it names the exception, which the log and the failure
    // keep (REQ-9809).
    if output.status.code() == Some(4) {
        let again = Command::new(javac)
            .args(&args)
            .arg("-XDdev")
            .output()
            .with_context(|| format!("running {}", javac.display()))?;
        // `Main.bugMessage` prints "An exception has occurred in the
        // compiler", then the exception and its stack.
        let trace: String = String::from_utf8_lossy(&again.stderr)
            .lines()
            .chain(String::from_utf8_lossy(&again.stdout).lines())
            .skip_while(|l| !l.starts_with("An exception has occurred"))
            .take(60)
            .collect::<Vec<_>>()
            .join("\n");
        let exception = trace
            .lines()
            .find(|l| l.starts_with("java.") || l.starts_with("com.sun."));
        if let (Some(lines), Some(exception)) = (read.failure.as_mut(), exception) {
            lines.push(exception.trim().to_string());
        }
        logged.push_str("\n--- the same run with -XDdev ---\n");
        logged.push_str(&trace);
    }
    fs::create_dir_all(dirs.logs)?;
    let log = dirs.logs.join(format!("{file_name}.log"));
    fs::write(&log, &logged).with_context(|| format!("writing {}", log.display()))?;
    if read.failure.is_none() {
        args.pop(); // The capture helper receives source operands separately.
        let options: Vec<_> = args.into_iter().map(OsString::from).collect();
        let files: Vec<_> = run
            .sources
            .iter()
            .map(|path| (path.clone(), path.display().to_string()))
            .collect();
        match super::type_records::java(javac, &options, &files) {
            Ok(types) => read.types = types,
            Err(error) => read.failure = Some(vec![format!("{error:#}")]),
        }
    }
    Ok(read)
}

/// The file name a build module's position-less diagnostics share, javac's
/// and Vlie's, so each counts as one line of the module at line 0
/// (REQ-7066).
fn module_line_file(module: &str) -> String {
    format!("<module {module}>")
}

/// What the build's annotation processors reported through javac, from the
/// `.vlie/captured.json` the sync wrote: the runs here leave the build's
/// processors off, Lombok's excepted (ADR-0616), so only the build's own
/// javac saw a processor's `Messager` and `Filer` diagnostics, which Vlie
/// reports from the same capture (ADR-0592, REQ-7073). A diagnostic of a file the
/// comparison doesn't read is left out; one of a compilation as a whole is
/// its build module's line.
pub fn captured_processor_diagnostics(
    project: &Path,
    files: &BTreeSet<String>,
) -> Vec<ToolDiagnostic> {
    let Some(model) = vlie_sync_dispatch::sync::capture::load_captured(project) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for compilation in &model.compilations {
        for d in compilation
            .diagnostics
            .iter()
            .filter(|d| d.processor.is_some() || d.key.contains(".proc."))
        {
            let level = match d.kind.as_str() {
                "ERROR" => Level::Error,
                "WARNING" | "MANDATORY_WARNING" => Level::Warning,
                _ => continue,
            };
            let file = match (&d.file, &compilation.module) {
                (Some(file), _) if files.contains(file) => file.clone(),
                (Some(_), _) | (None, None) => continue,
                (None, Some(module)) => module_line_file(module),
            };
            out.push(ToolDiagnostic::new(
                file,
                d.line,
                d.column,
                d.key.clone(),
                level,
            ));
        }
    }
    out
}

/// The position-less diagnostics of a run that compiled, as lines of its
/// build module at line 0 (REQ-7066): each diagnostic javac printed with no
/// file, and `warnings.and.werror` where the build passes `-Werror`, which
/// the run leaves out. javac's `JavaCompiler.errorCount` reports that error
/// once a run with `-Werror` ends with a warning and no error, and the run's
/// own warnings are the ones `-Werror` would count, those of a class file
/// included, because the option changes no other diagnostic.
pub fn position_less(run: &Run, output: &JavacOutput) -> Vec<ToolDiagnostic> {
    if output.failure.is_some() {
        return Vec::new();
    }
    let line =
        |key: String, level| ToolDiagnostic::new(module_line_file(&run.module), 0, 0, key, level);
    let mut lines: Vec<ToolDiagnostic> = output
        .unattributed
        .iter()
        .filter_map(|text| Some(line(key_of(text), level_of(text)?)))
        .collect();
    let mut levels = output
        .diagnostics
        .iter()
        .chain(&lines)
        .map(|d| d.level)
        .chain(output.elsewhere.iter().map(|(level, _)| *level))
        .peekable();
    let warned_only = levels.peek().is_some() && levels.all(|level| level == Level::Warning);
    if run.werror && warned_only {
        lines.push(line(
            "compiler.err.warnings.and.werror".to_string(),
            Level::Error,
        ));
    }
    lines
}

/// `vlie check`'s diagnostics on `project` at `setting`, each naming its file
/// by its full path. Vlie reads the platform of the reference JDK `jdk` for a
/// compilation whose model names none, as the javac runs do.
fn run_vlie(
    vlie: &Path,
    jdk: &Path,
    project: &Path,
    setting: Setting,
    scratch: &Path,
) -> Result<(Vec<ToolDiagnostic>, Vec<TypeRecord>)> {
    let mut command = check_command(vlie);
    let type_output = scratch.join("vlie-type-model.json");
    super::type_records::configure_vlie(&mut command, &type_output)?;
    if setting == Setting::All {
        let config = scratch.join("all-lints.vlie.toml");
        fs::write(&config, super::all_lints_toml())
            .with_context(|| format!("writing {}", config.display()))?;
        command.arg("--config").arg(&config);
    }
    let output = command
        .arg("--project")
        .arg(project)
        .env("JAVA_HOME", jdk)
        .env("VLIE_NO_DAEMON", "1")
        .output()
        .with_context(|| format!("running {}", vlie.display()))?;
    let mut diagnostics = check_diagnostics(&output)?;
    let absolute = |file: &mut String| {
        if !Path::new(file).is_absolute() {
            *file = project.join(&*file).display().to_string();
        }
    };
    for diagnostic in &mut diagnostics {
        absolute(&mut diagnostic.file);
        for related in &mut diagnostic.related {
            absolute(&mut related.file);
        }
    }
    let types = super::type_records::read_vlie(&type_output)?;
    Ok((diagnostics, types))
}

/// One project's comparison at one setting.
#[derive(Debug, Serialize)]
pub struct ProjectReport {
    pub project: String,
    pub setting: &'static str,
    #[serde(flatten)]
    pub split: Split,
    /// javac's diagnostics that name no file, by the run that printed them,
    /// which no line can pair with. Their errors count as setup
    /// (REQ-9791).
    pub unattributed: BTreeMap<String, Vec<String>>,
    /// The runs that left no verdict, by run, with the reasons, such as
    /// javac's `error:` lines where it exited before compiling. Their files
    /// and their modules' lines enter no figure (REQ-9809).
    pub failed_runs: BTreeMap<String, Vec<String>>,
    /// The runs whose model level javac doesn't accept, by run, with the
    /// level the model names and the one the run compiled at (REQ-9808).
    pub moved_levels: BTreeMap<String, (u32, u32)>,
    /// The runs that compiled against their build's own JDK, by run: with
    /// `--system` naming it, or with its own javac where the reference javac
    /// refuses the compilation (REQ-7063).
    pub platforms: BTreeMap<String, String>,
    /// The nested builds whose own build failed upstream, so the sync kept
    /// no model of them, by path, with their error (REQ-7067).
    pub failed_builds: BTreeMap<String, String>,
    /// The builds that synced without every dependency, by path, with the
    /// report naming them, one line per module (REQ-8661).
    pub unresolved_builds: BTreeMap<String, String>,
    /// The runs that ran the build's Lombok (ADR-0616).
    pub lombok_runs: Vec<String>,
    /// The Vlie-only lines in files of those runs that use Lombok, which
    /// track any remaining gaps between the bundled Lombok extension
    /// (`SPC-0331`) and what Lombok's annotation processor generates.
    pub lombok_vlie_only_lines: usize,
    pub report: Report,
}

/// The build module whose descriptor is `file`, as
/// [`ProjectConfig::descriptor_of`] names it, where `vlie check` prints a
/// compilation-level diagnostic (ADR-0545).
pub fn descriptor_module(config: &ProjectConfig, project: &Path, file: &str) -> Option<String> {
    let file = Path::new(file);
    let file = if file.is_absolute() {
        file.to_path_buf()
    } else {
        project.join(file)
    };
    config
        .modules
        .iter()
        .find(|m| config.descriptor_of(project, m) == file)
        .map(|m| m.id.clone())
}

/// A report's javac-only lines, split by what they measure (REQ-9791).
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Split {
    /// Lines whose keys all say the comparison's setup differs from the
    /// build's.
    pub setup_lines: usize,
    /// Each setup key with how many times it appeared.
    pub setup_keys: BTreeMap<String, usize>,
    /// Other lines in a file that has a setup line, which are most often its
    /// cascade, such as an `@Override` of a supertype javac couldn't resolve.
    /// They're kept apart from both other counts, because a real miss can sit
    /// in such a file too.
    pub setup_cascade_lines: usize,
    /// The remaining lines: Vlie's misses.
    pub javac_only_lines: usize,
}

/// Whether a source file names a Lombok annotation, by its import or its
/// qualified name, each of which spells the package `lombok.`.
pub fn uses_lombok(text: &str) -> bool {
    text.contains("lombok.")
}

/// Whether every javac key on `line` is a setup key.
fn is_setup(line: &report::LineVerdict) -> bool {
    line.compiler
        .iter()
        .all(|c| SETUP_KEYS.contains(&c.key.as_str()))
}

/// Splits `report`'s compiler-only lines into setup, its cascade and Vlie's
/// misses.
pub fn split_setup(report: &Report) -> Split {
    let only: Vec<_> = report
        .lines
        .iter()
        .filter(|l| l.position == "compiler_only")
        .collect();
    let setup_files: BTreeSet<&str> = only
        .iter()
        .filter(|l| is_setup(l))
        .map(|l| l.file.as_str())
        .collect();
    let mut split = Split::default();
    for line in &only {
        if is_setup(line) {
            split.setup_lines += 1;
            for c in &line.compiler {
                *split.setup_keys.entry(c.key.clone()).or_default() += 1;
            }
        } else if setup_files.contains(line.file.as_str()) {
            split.setup_cascade_lines += 1;
        } else {
            split.javac_only_lines += 1;
        }
    }
    split
}

/// What every comparison of the invocation shares.
struct Tools<'a> {
    jdk: &'a Path,
    /// The reference JDK's javac.
    javac: PathBuf,
    version: &'a str,
    levels: Levels,
    vlie: &'a Path,
    key_map: KeyMap,
}

/// Compare every project in `projects` at both settings and write each
/// report under `out`.
///
/// # Errors
///
/// A Vlie run without a verdict ends the comparison, because it covers the
/// whole project, and so does a project none of whose javac runs gives one,
/// once its reports are written.
pub fn run(projects: &[PathBuf], jdk: &Path, version: &str, vlie: &Path, out: &Path) -> Result<()> {
    let tools = Tools {
        jdk,
        javac: crate::jdk::javac(jdk),
        version,
        levels: Levels::of_version(version)
            .with_context(|| format!("reading a Java feature version from {version:?}"))?,
        vlie,
        key_map: KeyMap::from_descriptors(),
    };
    let mut javacs = Javacs::new()?;
    let mut unjudged = Vec::new();
    for (name, project) in named_projects(projects)? {
        let (name, project) = (name.as_str(), project.as_path());
        let config = vlie_sync_dispatch::load_project_config(project)?.with_context(|| {
            format!(
                "{} has no .vlie/project.json; run `vlie sync` in it first",
                project.display()
            )
        })?;
        print_failed_builds(name, &config.failed_builds);
        for setting in [Setting::Default, Setting::All] {
            let dir = out.join(name).join(setting.name());
            let compared =
                compare_project(&tools, &mut javacs, (name, project), &config, setting, &dir)
                    .with_context(|| format!("comparing {name} [{}]", setting.name()))?;
            if !compared {
                unjudged.push(format!("{name} [{}]", setting.name()));
            }
        }
    }
    writeln!(std::io::stdout(), "reports: {}", out.display()).expect("writing oracle output");
    if !unjudged.is_empty() {
        bail!(
            "no javac run gave a verdict, so nothing was compared: {}",
            unjudged.join(", ")
        );
    }
    Ok(())
}

/// Each project with the name of its directory, which names its reports.
fn named_projects(projects: &[PathBuf]) -> Result<BTreeMap<String, PathBuf>> {
    let mut named = BTreeMap::new();
    for project in projects {
        let project = fs::canonicalize(project)
            .with_context(|| format!("no project at {}", project.display()))?;
        let name = project
            .file_name()
            .map_or_else(|| "project".into(), |n| n.to_string_lossy().into_owned());
        if let Some(other) = named.insert(name.clone(), project.clone())
            && other != project
        {
            bail!(
                "{} and {} are both called `{name}`, which names their reports; compare them \
                 with an --out each",
                other.display(),
                project.display()
            );
        }
    }
    Ok(named)
}

fn print_failed_builds(name: &str, builds: &[FailedBuild]) {
    for failed in builds {
        let path = &failed.path;
        if failed.unresolved_only {
            for line in failed.error.lines() {
                writeln!(
                    std::io::stderr(),
                    "{name}: the build in {path} left dependencies unresolved: {line}"
                )
                .expect("writing oracle output");
            }
        } else {
            let error = failed.error.lines().next().unwrap_or("");
            writeln!(
                std::io::stderr(),
                "{name}: the build in {path} failed upstream, so its files compare with nothing: {error}"
            )
            .expect("writing oracle output");
        }
    }
}

/// What javac's runs of one project at one setting gave.
#[derive(Default)]
struct Compiled {
    diagnostics: Vec<ToolDiagnostic>,
    types: Vec<TypeRecord>,
    unattributed: BTreeMap<String, Vec<String>>,
    failed_runs: BTreeMap<String, Vec<String>>,
    moved_levels: BTreeMap<String, (u32, u32)>,
    platforms: BTreeMap<String, String>,
    /// The keys of the diagnostics that name a file no run compiles.
    unplaced: KeyCounts,
    /// Every file a run judged.
    files: BTreeSet<String>,
    /// Every file of a run without a verdict, whatever other run holds it.
    failed_files: BTreeSet<String>,
    /// What the position-less lines of those runs' modules are named.
    failed_modules: BTreeSet<String>,
}

/// Runs javac for each of `runs`, in their order.
fn compile(
    tools: &Tools<'_>,
    javacs: &mut Javacs,
    runs: &[Run],
    setting: Setting,
    dirs: &Dirs<'_>,
) -> Result<Compiled> {
    let mut compiled = Compiled::default();
    for run in runs {
        let platform = run.platform(tools.jdk, tools.levels);
        let mut javac = tools.javac.clone();
        match &platform {
            Platform::Own => {}
            Platform::System(home) => {
                let system = format!("--system {}", home.display());
                compiled.platforms.insert(run.name.clone(), system);
            }
            Platform::Javac(home) => {
                javac = crate::jdk::javac(home);
                let own = format!("javac of {}", home.display());
                compiled.platforms.insert(run.name.clone(), own);
            }
        }
        if let (Some(requested), Some((level, _))) = (run.requested_level, run.level)
            && !matches!(platform, Platform::Javac(_))
        {
            compiled
                .moved_levels
                .insert(run.name.clone(), (requested, level));
        }
        let output = run_javac(javacs, &javac, run, setting, &platform, dirs)?;
        let sources = run.sources.iter().map(|s| s.display().to_string());
        if !output.unattributed.is_empty() {
            compiled
                .unattributed
                .insert(run.name.clone(), output.unattributed.clone());
        }
        if let Some(failure) = output.failure {
            compiled.failed_runs.insert(run.name.clone(), failure);
            compiled.failed_files.extend(sources);
            compiled
                .failed_modules
                .insert(module_line_file(&run.module));
            continue;
        }
        compiled.files.extend(sources);
        compiled.diagnostics.extend(position_less(run, &output));
        compiled.diagnostics.extend(output.diagnostics);
        compiled.types.extend(output.types);
        for (_, key) in output.elsewhere {
            count(&mut compiled.unplaced, key);
        }
    }
    let Compiled {
        files,
        failed_files,
        ..
    } = &mut compiled;
    files.retain(|file| !failed_files.contains(file));
    Ok(compiled)
}

/// Compares one project at `setting` and writes its report into `dir`.
/// Returns whether any run gave a verdict to compare.
fn compare_project(
    tools: &Tools<'_>,
    javacs: &mut Javacs,
    (name, project): (&str, &Path),
    config: &ProjectConfig,
    setting: Setting,
    dir: &Path,
) -> Result<bool> {
    if dir.exists() {
        fs::remove_dir_all(dir).with_context(|| format!("clearing {}", dir.display()))?;
    }
    let scratch = dir.join("scratch");
    fs::create_dir_all(&scratch)?;
    let runs = plan(config, project, &dir.join("classes"), tools.levels);
    if runs.is_empty() {
        bail!("{} names no Java source to compile", project.display());
    }
    let dirs = Dirs {
        scratch: &scratch,
        logs: &dir.join("javac"),
    };
    let mut compiled = compile(tools, javacs, &runs, setting, &dirs)?;
    for (run, lines) in &compiled.failed_runs {
        writeln!(
            std::io::stderr(),
            "{name} [{}]: javac didn't compile {run}: {}",
            setting.name(),
            lines.join("; ")
        )
        .expect("writing oracle output");
    }
    let files = &compiled.files;
    compiled
        .diagnostics
        .extend(captured_processor_diagnostics(project, files));
    // A line of a module, or of a file no failed run holds.
    let judged = |d: &ToolDiagnostic| {
        if d.line == 0 {
            !compiled.failed_modules.contains(&d.file)
        } else {
            files.contains(&d.file)
        }
    };
    compiled.diagnostics.retain(judged);

    let (reported, vlie_type_model) = run_vlie(tools.vlie, tools.jdk, project, setting, &scratch)?;
    let mut vlie_diagnostics = Vec::new();
    let mut unplaced = KeyCounts::new();
    for mut d in reported {
        if d.line == 0 {
            // A compilation-level diagnostic, printed against its module's
            // build descriptor with the module it names (REQ-7066). Several
            // modules may share a descriptor, as spring-framework's, whose
            // build files Gradle names after their projects, all fall back to
            // `.vlie/project.json`; only the default compilation's needs the
            // descriptor.
            let module = match d.module.take() {
                Some(module) if module != "default" => Some(module),
                _ => descriptor_module(config, project, &d.file),
            };
            let Some(module) = module else {
                count(&mut unplaced, d.key);
                continue;
            };
            d.file = module_line_file(&module);
        }
        if judged(&d) {
            vlie_diagnostics.push(d);
        } else if d.line != 0 && !compiled.failed_files.contains(&d.file) {
            count(&mut unplaced, d.key);
        }
    }

    let versions = BTreeMap::from([
        ("javac".to_string(), tools.version.to_string()),
        ("kotlinc".to_string(), "not run".to_string()),
    ]);
    let files: Vec<String> = compiled.files.into_iter().collect();
    let mut report = report::compare(
        &files,
        &compiled.diagnostics,
        &vlie_diagnostics,
        &tools.key_map,
        versions,
    );
    report.inferred_types = report::compare_file_types(&files, compiled.types, vlie_type_model);
    report.unplaced = Unplaced {
        compiler: compiled.unplaced,
        vlie: unplaced,
    };
    report.failed_runs = compiled
        .failed_runs
        .iter()
        .map(|(run, lines)| FailedRun {
            bundle: run.clone(),
            tool: "javac",
            reason: lines.join("; "),
        })
        .collect();
    let lombok_runs: Vec<&Run> = runs.iter().filter(|r| r.lombok.is_some()).collect();
    let lombok_files: BTreeSet<String> = lombok_runs
        .iter()
        .flat_map(|r| &r.sources)
        .filter(|s| fs::read_to_string(s).is_ok_and(|text| uses_lombok(&text)))
        .map(|s| s.display().to_string())
        .collect();
    let lombok_vlie_only_lines = report
        .lines
        .iter()
        .filter(|l| l.position == "vlie_only" && lombok_files.contains(&l.file))
        .count();
    let (failed_builds, unresolved_builds) = split_builds(&config.failed_builds);
    let result = ProjectReport {
        project: name.to_string(),
        setting: setting.name(),
        split: split_setup(&report),
        unattributed: compiled.unattributed,
        failed_runs: compiled.failed_runs,
        moved_levels: compiled.moved_levels,
        platforms: compiled.platforms,
        failed_builds,
        unresolved_builds,
        lombok_runs: lombok_runs.iter().map(|r| r.name.clone()).collect(),
        lombok_vlie_only_lines,
        report,
    };
    print_project(&result, files.len(), runs.len());
    report::write_json_report(&dir.join("report.json"), &result)?;
    fs::remove_dir_all(&scratch).ok();
    Ok(!files.is_empty())
}

/// Prints the figures of one project's comparison over `files` files and
/// `runs` javac runs.
fn print_project(result: &ProjectReport, files: usize, runs: usize) {
    let s = &result.report.summary;
    let without_a_file = result
        .unattributed
        .values()
        .flatten()
        .filter(|d| d.starts_with("compiler.err."))
        .count();
    writeln!(
        std::io::stdout(),
        "{} [{}]: {files} file(s), {runs} javac run(s), {} failed; paired {} ({} match), javac only {}, setup {} (+{} cascade, {without_a_file} without a file), Vlie only {} ({} in Lombok files); outside every figure: {}",
        result.project,
        result.setting,
        result.failed_runs.len(),
        s.position_paired,
        s.code_match,
        result.split.javac_only_lines,
        result.split.setup_lines,
        result.split.setup_cascade_lines,
        s.position_vlie_only,
        result.lombok_vlie_only_lines,
        report::left_out(&result.report.unplaced, &result.report.outside_comparison),
    )
    .expect("writing oracle output");
}

/// The errors of the builds that failed and of those that only left
/// dependencies unresolved, each by the build's path.
pub fn split_builds(
    builds: &[FailedBuild],
) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let of = |unresolved_only: bool| {
        builds
            .iter()
            .filter(|b| b.unresolved_only == unresolved_only)
            .map(|b| (b.path.clone(), b.error.clone()))
            .collect()
    };
    (of(false), of(true))
}
