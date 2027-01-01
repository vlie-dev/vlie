// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The default and `--isolate` modes of `cargo xtask oracle`: compare the
//! Java and Kotlin files under the given paths, copied into generated
//! projects.
//!
//! Each input is one module per Kotlin language version, for Vlie and for
//! the compilers alike, so neither sees a declaration the other doesn't
//! (REQ-9746): kotlinc compiles a module's Kotlin files beside its Java
//! files, and javac its Java files against the classes kotlinc wrote.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, anyhow, bail};
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::KotlinVersion;
use vlie_fixtures::inferred_types::TypeRecord;
use vlie_fixtures::{FixtureCompiler, ReferencePins, fixture_header_line};
use vlie_sync_dispatch::sync::{
    CompilerConfig, DependencyConfig, ModuleConfig, PROJECT_CONFIG_VERSION, ProjectConfig,
    SourceRootConfig, write_project_config,
};
use walkdir::WalkDir;

use super::check::{abnormal_exit, check_command, check_diagnostics, first_line};
use super::javac::{FullPathJavac, Printed, failure, key_of, write_argfile};
use super::parse::{Level, ToolDiagnostic, unplaced_kotlinc_key};
use super::report::{self, FailedRun, KeyCounts, Unplaced, count};
use super::staged::StagedPaths;
use super::{
    KeyMap, KotlinStdlib, OracleArgs, all_lints_toml, clear_work, kotlin_stdlib, kotlinc_versions,
    parse_kotlinc_line, type_records,
};
use crate::kotlinc::reference_kotlinc;

/// One input file copied into the scratch directory.
struct Staged {
    /// The name the report uses, relative to the scratch source root.
    name: String,
    /// The copy's absolute path.
    path: PathBuf,
    /// The generated project the copy belongs to.
    project: PathBuf,
    /// The source root of the copy's module: one module per input, so an
    /// input sees no other input's types (ADR-0387).
    root: PathBuf,
    java: bool,
    /// The Kotlin language version the file's `//! language-version:` header
    /// states, which selects its compiler and its module's version.
    language_version: Option<KotlinVersion>,
}

/// The files of one input at one language version, which each tool analyzes
/// together and apart from every other module.
struct Module<'a> {
    root: &'a Path,
    language_version: Option<KotlinVersion>,
    /// The standard library of the kotlinc that compiles the module's Kotlin
    /// files; `None` for a module without one.
    stdlib: Option<&'a KotlinStdlib>,
    files: Vec<&'a Staged>,
}

/// One generated project and its modules, in staging order.
struct Project<'a> {
    dir: &'a Path,
    modules: Vec<Module<'a>>,
}

impl<'a> Project<'a> {
    fn files(&self) -> impl Iterator<Item = &'a Staged> + '_ {
        self.modules.iter().flat_map(|m| m.files.iter().copied())
    }
}

/// The reference compilers the inputs select, each found or downloaded once.
struct Compilers {
    pins: ReferencePins,
    /// The JDK whose javac compiles the Java files, when there are any.
    jdk: Option<Jdk>,
    /// Each kotlinc that compiles a Kotlin file, by its version.
    kotlincs: BTreeMap<String, Kotlinc>,
}

struct Jdk {
    home: PathBuf,
    javac: PathBuf,
    launcher: FullPathJavac,
    version: String,
}

struct Kotlinc {
    stdlib: KotlinStdlib,
    /// The compiler plugin that records the types of a compilation.
    type_plugin: PathBuf,
}

impl Compilers {
    fn find(root: &Path, args: &OracleArgs, staged: &[Staged], work: &Path) -> Result<Self> {
        let pins = crate::jdk::pins(root)?;
        let mut kotlincs = BTreeMap::new();
        for file in staged.iter().filter(|file| !file.java) {
            let version = pins.version_for(FixtureCompiler::Kotlinc(file.language_version));
            if kotlincs.contains_key(version) {
                continue;
            }
            let home = reference_kotlinc(version)?;
            let scratch = work.join("type-plugins").join(version);
            fs::create_dir_all(&scratch)?;
            let kotlinc = Kotlinc {
                stdlib: kotlin_stdlib(&home)?,
                type_plugin: type_records::kotlin_plugin(&home, &scratch)?,
            };
            kotlincs.insert(version.to_string(), kotlinc);
        }
        let jdk = if staged.iter().any(|file| file.java) {
            let version = pins.javac.version.clone();
            let home = crate::jdk::reference_jdk(args.java.as_deref(), &version)?;
            let javac = crate::jdk::javac(&home);
            let launcher = FullPathJavac::build(&javac, work.join("full-path-javac"))?;
            Some(Jdk {
                home,
                javac,
                launcher,
                version,
            })
        } else {
            None
        };
        Ok(Self {
            pins,
            jdk,
            kotlincs,
        })
    }

    /// The kotlinc that compiles a file of `language_version`.
    fn kotlinc(&self, language_version: Option<KotlinVersion>) -> Result<&Kotlinc> {
        let version = self
            .pins
            .version_for(FixtureCompiler::Kotlinc(language_version));
        self.kotlincs
            .get(version)
            .with_context(|| format!("no input selected kotlinc {version}"))
    }

    /// The version of each compiler that ran, as the report names them
    /// (REQ-9704).
    fn versions(&self) -> BTreeMap<String, String> {
        let javac = self.jdk.as_ref().map_or("not run", |jdk| &jdk.version);
        let kotlincs = self.kotlincs.values().map(|k| k.stdlib.version.as_str());
        BTreeMap::from([
            ("javac".to_string(), javac.to_string()),
            ("kotlinc".to_string(), kotlinc_versions(kotlincs)),
        ])
    }
}

/// What one tool found in the files it was given.
#[derive(Default)]
struct Findings {
    diagnostics: Vec<ToolDiagnostic>,
    types: Vec<TypeRecord>,
    /// The keys of its diagnostics that name none of the files.
    unplaced: KeyCounts,
    /// Whether the compiler rejected its sources, so it wrote no classes.
    rejected: bool,
}

/// One tool's run, and the files it gives a verdict on. A run that ended
/// without one is an error that says why (REQ-9701).
struct ToolRun<'a> {
    tool: &'static str,
    bundle: String,
    files: Vec<&'a Staged>,
    result: Result<Findings>,
}

/// Compares the files `args` names and writes the report to `out`.
pub(super) fn run(args: &OracleArgs, root: &Path, vlie: &Path, out: &Path) -> Result<()> {
    let work = root.join("target/oracle/run");
    let _lock = clear_work(&work)?;
    let staged = stage_inputs(&args.paths, &work, args.isolate)?;
    if staged.is_empty() {
        bail!("no .java or .kt files under the given paths");
    }
    let compilers = Compilers::find(root, args, &staged, &work)?;
    let projects = group_projects(&staged, &compilers)?;
    let toml = all_lints_toml();
    for project in &projects {
        write_project(project, &toml)?;
    }

    let modules: Vec<(&Path, &Module<'_>)> = projects
        .iter()
        .flat_map(|project| project.modules.iter().map(|module| (project.dir, module)))
        .collect();
    let compiled: Vec<ToolRun<'_>> = modules
        .par_iter()
        .enumerate()
        .flat_map_iter(|(index, (project, module))| {
            let classes = work.join("classes").join(index.to_string());
            compile_module(&compilers, project, module, &classes)
        })
        .collect();
    let jobs = if projects.len() > 1 { "1" } else { "0" };
    let checked: Vec<ToolRun<'_>> = projects
        .par_iter()
        .map(|project| {
            let files: Vec<&Staged> = project.files().collect();
            ToolRun {
                tool: "vlie",
                bundle: bundle_name(&files, project.dir, project.dir),
                result: run_vlie(vlie, project, &compilers, jobs),
                files,
            }
        })
        .collect();

    let mut failed_runs = Vec::new();
    let mut unjudged: FxHashSet<&str> = FxHashSet::default();
    for run in compiled.iter().chain(&checked) {
        if let Err(reason) = &run.result {
            unjudged.extend(run.files.iter().map(|file| file.name.as_str()));
            failed_runs.push(FailedRun {
                bundle: run.bundle.clone(),
                tool: run.tool,
                reason: format!("{reason:#}"),
            });
        }
    }
    let names: Vec<String> = staged
        .iter()
        .filter(|file| !unjudged.contains(file.name.as_str()))
        .map(|file| file.name.clone())
        .collect();
    let judged = |runs: Vec<ToolRun<'_>>| {
        let mut all = Findings::default();
        for run in runs {
            let Ok(found) = run.result else {
                continue;
            };
            // What the run says of no file belongs to its files as a whole,
            // so it enters the figures only with one of them.
            if run
                .files
                .iter()
                .all(|file| unjudged.contains(file.name.as_str()))
            {
                continue;
            }
            all.diagnostics.extend(
                found
                    .diagnostics
                    .into_iter()
                    .filter(|d| !unjudged.contains(d.file.as_str())),
            );
            all.types.extend(found.types);
            for (key, n) in found.unplaced {
                *all.unplaced.entry(key).or_default() += n;
            }
        }
        all
    };
    let (compiler, vlie) = (judged(compiled), judged(checked));

    let mut report = report::compare(
        &names,
        &compiler.diagnostics,
        &vlie.diagnostics,
        &KeyMap::from_descriptors(),
        compilers.versions(),
    );
    report.inferred_types = report::compare_file_types(&names, compiler.types, vlie.types);
    report.failed_runs = failed_runs;
    report.unplaced = Unplaced {
        compiler: compiler.unplaced,
        vlie: vlie.unplaced,
    };
    report::write_json_report(out, &report)?;

    println!(
        "oracle: {} file(s), {} compared; javac {}; kotlinc {}",
        staged.len(),
        names.len(),
        report.versions["javac"],
        report.versions["kotlinc"],
    );
    report::print_summary(&report);
    println!("report: {}", out.display());
    if names.is_empty() {
        bail!("no tool run gave a verdict, so nothing was compared");
    }
    Ok(())
}

/// Copies every Java and Kotlin file under `paths` into a generated project
/// under `work`, keeping each file's path relative to the input it came
/// from. Without `isolate`, every file goes into one project at `work`; with
/// it, each file gets a project of its own, because a module in a shared
/// project still sees its sibling modules, and an input written to compile
/// alone would then resolve names from another input.
fn stage_inputs(paths: &[PathBuf], work: &Path, isolate: bool) -> Result<Vec<Staged>> {
    let mut staged = Vec::new();
    for (index, input) in paths.iter().enumerate() {
        let base = if input.is_file() {
            input.parent().unwrap_or(Path::new("."))
        } else {
            input.as_path()
        };
        for entry in WalkDir::new(input).sort_by_file_name() {
            let entry = entry.with_context(|| format!("reading {}", input.display()))?;
            let path = entry.path();
            let java = match path.extension().and_then(|e| e.to_str()) {
                Some("java") => true,
                Some("kt") => false,
                _ => continue,
            };
            if !path.is_file() {
                continue;
            }
            // The compilers decode a source themselves, so its bytes are
            // staged as they stand.
            let bytes = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
            let language_version = if java {
                None
            } else {
                language_version_header(&String::from_utf8_lossy(&bytes))
                    .with_context(|| format!("reading {}", path.display()))?
            };
            let rel = path.strip_prefix(base).unwrap_or(path);
            // Several inputs keep their files apart by the input's position.
            let input_dir = (paths.len() > 1).then(|| index.to_string());
            let rel = input_dir
                .as_ref()
                .map_or_else(|| rel.to_path_buf(), |dir| Path::new(dir).join(rel));
            let project = if isolate {
                work.join("projects").join(format!("p{}", staged.len()))
            } else {
                work.to_path_buf()
            };
            // Files of another language version are a module of their own.
            let below = project.join(match language_version {
                Some(level) => format!("kotlin-{level}"),
                None => "src".to_string(),
            });
            let target = below.join(&rel);
            let root = match input_dir {
                Some(dir) if !isolate => below.join(dir),
                _ => below,
            };
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&target, bytes)?;
            staged.push(Staged {
                name: rel.to_string_lossy().replace('\\', "/"),
                path: target,
                project,
                root,
                java,
                language_version,
            });
        }
    }
    Ok(staged)
}

/// The Kotlin language version a source's `//!` header states, as a fixture
/// states it.
fn language_version_header(text: &str) -> Result<Option<KotlinVersion>> {
    text.lines()
        .take_while(|line| line.starts_with("//!"))
        .filter_map(fixture_header_line)
        .find(|(key, _)| *key == "language-version")
        .map(|(_, value)| value.parse().map_err(anyhow::Error::from))
        .transpose()
}

/// Groups the staged files by their generated project and, in it, by their
/// module, in staging order.
fn group_projects<'a>(staged: &'a [Staged], compilers: &'a Compilers) -> Result<Vec<Project<'a>>> {
    let mut projects: Vec<Project<'a>> = Vec::new();
    let mut by_dir: FxHashMap<&Path, usize> = FxHashMap::default();
    // A source root holds one module, and lies in one project.
    let mut by_root: FxHashMap<&Path, usize> = FxHashMap::default();
    for file in staged {
        let project = *by_dir.entry(&file.project).or_insert_with(|| {
            projects.push(Project {
                dir: &file.project,
                modules: Vec::new(),
            });
            projects.len() - 1
        });
        let modules = &mut projects[project].modules;
        let module = *by_root.entry(&file.root).or_insert_with(|| {
            modules.push(Module {
                root: &file.root,
                language_version: file.language_version,
                stdlib: None,
                files: Vec::new(),
            });
            modules.len() - 1
        });
        let module = &mut modules[module];
        if !file.java && module.stdlib.is_none() {
            module.stdlib = Some(&compilers.kotlinc(file.language_version)?.stdlib);
        }
        module.files.push(file);
    }
    Ok(projects)
}

/// Writes a project model so `vlie check` treats the copy as a project with
/// a complete classpath; a bare directory hides resolution errors. The
/// project has one module per input, holding its source root, with no edge
/// between them, so one run reports what a run per input reports
/// (ADR-0387), with the standard library of the module's kotlinc on the
/// classpath of each module that holds Kotlin files (REQ-9723), and `toml`,
/// which turns every lint on, as its `.vlie.toml`.
fn write_project(project: &Project<'_>, toml: &str) -> Result<()> {
    let source_root = |root: &Path, language: &str| SourceRootConfig {
        path: root.to_string_lossy().into_owned(),
        kind: "source".to_string(),
        language: Some(language.to_string()),
        generated: false,
        package_prefix: None,
        excludes: Vec::new(),
    };
    let dependencies = |stdlib: Option<&KotlinStdlib>| -> Vec<DependencyConfig> {
        stdlib
            .map(|stdlib| DependencyConfig {
                id: format!("org.jetbrains.kotlin:kotlin-stdlib:{}", stdlib.version),
                group: "org.jetbrains.kotlin".to_string(),
                artifact: "kotlin-stdlib".to_string(),
                version: stdlib.version.clone(),
                classifier: None,
                path: stdlib.jar.to_string_lossy().into_owned(),
                source_path: None,
                scope: "compile".to_string(),
                direct: true,
            })
            .into_iter()
            .collect()
    };
    let config = ProjectConfig {
        model_features: 0,
        module_edges_complete: Some(true),
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
        version: PROJECT_CONFIG_VERSION,
        synced_at: None,
        build_system: Some("oracle".to_string()),
        working_set: Vec::new(),
        modules: project
            .modules
            .iter()
            .enumerate()
            .map(|(index, module)| ModuleConfig {
                id: format!(":oracle{index}"),
                display_name: Some(format!("oracle{index}")),
                path: Some(module.root.to_string_lossy().into_owned()),
                source_roots: vec![
                    source_root(module.root, "java"),
                    source_root(module.root, "kotlin"),
                ],
                dependencies: dependencies(module.stdlib),
                dependency_refs: Vec::new(),
                module_deps: Vec::new(),
                compiler: module.language_version.map(|level| CompilerConfig {
                    java_release: None,
                    java_source: None,
                    java_target: None,
                    kotlin_version: None,
                    kotlin_api_version: None,
                    kotlin_language_version: Some(level.to_string()),
                    kotlin_plugin_ids: Vec::new(),
                    annotation_processors: Vec::new(),
                    java_compiler_args: Vec::new(),
                    java_compiler_command_line: false,
                    kotlin_compiler_args: Vec::new(),
                }),
                compilations: Vec::new(),
                java_module: None,
                declared_java_module: None,
                coordinates: None,
                exported_classpath: Vec::new(),
                exported_classpath_incomplete: false,
                unresolved_dependencies: Vec::new(),
            })
            .collect(),
        jar_pool: Vec::new(),
    };
    write_project_config(project.dir, &config).context("writing .vlie/project.json")?;
    let path = project.dir.join(".vlie.toml");
    fs::write(&path, toml).with_context(|| format!("writing {}", path.display()))
}

/// How a failed run names the files it covered: the one file, or the
/// directory of the staging that holds them.
fn bundle_name(files: &[&Staged], root: &Path, project: &Path) -> String {
    if let [file] = files {
        return file.name.clone();
    }
    let below = root.strip_prefix(project).unwrap_or(root);
    if below.as_os_str().is_empty() {
        "every input".to_string()
    } else {
        below.to_string_lossy().replace('\\', "/")
    }
}

/// Compiles `module` into `classes`: its Kotlin files first, beside its Java
/// files, and then its Java files against the classes that wrote.
fn compile_module<'a>(
    compilers: &Compilers,
    project: &Path,
    module: &Module<'a>,
    classes: &Path,
) -> Vec<ToolRun<'a>> {
    let (java, kotlin): (Vec<&Staged>, Vec<&Staged>) =
        module.files.iter().copied().partition(|file| file.java);
    let mut runs = Vec::new();
    let mut class_path = Vec::new();
    let mut kotlin_compiled = true;
    if !kotlin.is_empty() {
        let result = run_kotlinc(compilers, module, &classes.join("kotlin"));
        kotlin_compiled = result.as_ref().is_ok_and(|found| !found.rejected);
        class_path.push(classes.join("kotlin"));
        class_path.extend(module.stdlib.map(|stdlib| stdlib.jar.clone()));
        runs.push(ToolRun {
            tool: "kotlinc",
            bundle: bundle_name(&kotlin, module.root, project),
            files: kotlin,
            result,
        });
    }
    if !java.is_empty() {
        let result = if kotlin_compiled {
            run_javac(compilers, &java, class_path, classes)
        } else {
            Err(anyhow!(
                "kotlinc wrote no classes for the module's Java files to compile against; \
                 --isolate compiles each file alone"
            ))
        };
        runs.push(ToolRun {
            tool: "javac",
            bundle: bundle_name(&java, module.root, project),
            files: java,
            result,
        });
    }
    runs
}

/// Runs javac at `-Xlint:all` over `files`, so every warning javac can give
/// is reported and compared, in the form and to the stage that Vlie reports.
fn run_javac(
    compilers: &Compilers,
    files: &[&Staged],
    mut class_path: Vec<PathBuf>,
    classes: &Path,
) -> Result<Findings> {
    let jdk = compilers.jdk.as_ref().context("a Java file needs a JDK")?;
    let out = classes.join("java");
    fs::create_dir_all(&out)?;
    // Without a class path javac reads the directory the oracle runs in.
    class_path.push(out.clone());
    let mut options: Vec<OsString> = [
        "-XDrawDiagnostics",
        "-Xlint:all",
        "-proc:none",
        "-XDshould-stop.ifError=FLOW",
        super::diagnostics_form(&[]),
        "-Xmaxerrs",
        "1000000",
        "-Xmaxwarns",
        "1000000",
        "-classpath",
    ]
    .map(OsString::from)
    .into();
    options.push(std::env::join_paths(class_path).context("joining javac's class path")?);
    options.push("-d".into());
    options.push(out.into());
    let argfile = classes.join("sources");
    let sources: Vec<PathBuf> = files.iter().map(|file| file.path.clone()).collect();
    write_argfile(&argfile, &sources)?;
    let output = jdk
        .launcher
        .command()
        .args(&options)
        .arg(format!("@{}", argfile.display()))
        .output()
        .with_context(|| format!("running {}", jdk.javac.display()))?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    if let Some(lines) = failure(output.status.code(), &text) {
        bail!("{}", lines.join("; "));
    }

    let by_path: FxHashMap<&Path, &str> = files
        .iter()
        .map(|file| (file.path.as_path(), file.name.as_str()))
        .collect();
    let mut found = Findings::default();
    let printed = Printed::read(&text);
    for mut diagnostic in printed.placed {
        match by_path.get(Path::new(&diagnostic.file)) {
            Some(name) => {
                diagnostic.file = (*name).to_string();
                found.diagnostics.push(diagnostic);
            }
            None => count(&mut found.unplaced, diagnostic.key),
        }
    }
    for text in &printed.unattributed {
        count(&mut found.unplaced, key_of(text));
    }
    for (_, key) in printed.of_class_files {
        count(&mut found.unplaced, key);
    }
    found.types = type_records::java(&jdk.javac, &options, &named(files))?;
    Ok(found)
}

/// The path of each file with the name the report uses for it.
fn named(files: &[&Staged]) -> Vec<(PathBuf, String)> {
    files
        .iter()
        .map(|file| (file.path.clone(), file.name.clone()))
        .collect()
}

/// Runs the kotlinc that `module`'s language version selects on the module's
/// files, with its default flags.
fn run_kotlinc(compilers: &Compilers, module: &Module<'_>, classes: &Path) -> Result<Findings> {
    let kotlinc = compilers.kotlinc(module.language_version)?;
    fs::create_dir_all(classes)?;
    let mut command = Command::new(&kotlinc.stdlib.kotlinc);
    let type_output = classes.with_extension("types.jsonl");
    type_records::configure_kotlin(&mut command, &kotlinc.type_plugin, &type_output)?;
    if let Some(level) = module.language_version {
        command.args(["-language-version".to_string(), level.to_string()]);
    }
    let output = command
        .arg("-Xrender-internal-diagnostic-names")
        .arg("-d")
        .arg(classes)
        .args(module.files.iter().map(|file| &file.path))
        .output()
        .context("running kotlinc")?;
    let text = String::from_utf8_lossy(&output.stderr);
    if let Some(exit) = abnormal_exit(output.status, &[0, 1]) {
        bail!("kotlinc {exit}{}", first_line(&text));
    }

    let paths = StagedPaths::new(
        std::env::current_dir().context("reading the working directory")?,
        module.files.iter().map(|file| (file.path.as_path(), *file)),
    );
    let mut found = Findings::default();
    for line in text.lines() {
        if let Some(mut diagnostic) = parse_kotlinc_line(line) {
            let file = paths.find(&diagnostic.file);
            found.rejected |= file.is_some() && diagnostic.level == Level::Error;
            // javac judges the Java files.
            match file.filter(|file| !file.java) {
                Some(file) => {
                    diagnostic.file.clone_from(&file.name);
                    found.diagnostics.push(diagnostic);
                }
                None => count(&mut found.unplaced, diagnostic.key),
            }
        } else if let Some(key) = unplaced_kotlinc_key(line) {
            count(&mut found.unplaced, key);
        }
    }
    if !output.status.success() && !found.rejected {
        bail!(
            "kotlinc exited with status 1 and printed no source error{}",
            first_line(&text)
        );
    }
    let kotlin: Vec<&Staged> = module.files.iter().copied().filter(|f| !f.java).collect();
    found.types = type_records::read_kotlin(&type_output, &named(&kotlin))?;
    Ok(found)
}

/// Runs `vlie check` at warning level on a generated project and names each
/// diagnostic by its staged file.
///
/// Vlie reads the platform and the standard library the compilers do:
/// `JAVA_HOME` names the reference JDK, and `KOTLIN_STDLIB` points Vlie's own
/// standard library detection at a jar the project model names. With several
/// projects each run gets one analysis thread, because the runs already
/// execute in parallel.
fn run_vlie(
    vlie: &Path,
    project: &Project<'_>,
    compilers: &Compilers,
    jobs: &str,
) -> Result<Findings> {
    let mut command = check_command(vlie);
    let type_output = project.dir.join(".vlie/oracle-types.json");
    type_records::configure_vlie(&mut command, &type_output)?;
    command
        .args(["--jobs", jobs])
        .arg("--config")
        .arg(project.dir.join(".vlie.toml"))
        .arg("--project")
        .arg(project.dir)
        .current_dir(project.dir)
        .env("VLIE_NO_DAEMON", "1");
    if let Some(jdk) = &compilers.jdk {
        command.env("JAVA_HOME", &jdk.home);
    }
    if let Some(stdlib) = project.modules.iter().find_map(|m| m.stdlib) {
        command.env("KOTLIN_STDLIB", &stdlib.jar);
    }
    let output = command
        .output()
        .with_context(|| format!("running {}", vlie.display()))?;

    let paths = StagedPaths::new(
        project.dir.to_path_buf(),
        project.files().map(|file| (file.path.as_path(), file)),
    );
    let mut found = Findings::default();
    for mut diagnostic in check_diagnostics(&output)? {
        // A related location in another file answers nothing here.
        diagnostic.related.retain_mut(|related| {
            let file = paths.find(&related.file);
            if let Some(file) = file {
                related.file.clone_from(&file.name);
            }
            file.is_some()
        });
        match paths.find(&diagnostic.file) {
            Some(file) => {
                diagnostic.file.clone_from(&file.name);
                found.diagnostics.push(diagnostic);
            }
            None => count(&mut found.unplaced, diagnostic.key),
        }
    }
    for mut record in type_records::read_vlie(&type_output)? {
        if let Some(file) = paths.find(&record.range.file) {
            record.range.file.clone_from(&file.name);
            found.types.push(record);
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn staged_roots(paths: &[PathBuf], work: &Path) -> Vec<(String, PathBuf)> {
        let staged = stage_inputs(paths, work, false).unwrap();
        staged.into_iter().map(|s| (s.name, s.root)).collect()
    }

    /// REQ-9746: files of one language version in two inputs are two
    /// modules, as files without a version are.
    #[test]
    fn a_language_version_keeps_the_module_of_each_input() {
        let dir = tempfile::tempdir().unwrap();
        let inputs = ["a", "b"].map(|input| {
            let input = dir.path().join(input);
            fs::create_dir(&input).unwrap();
            fs::write(input.join("K.kt"), "//! language-version: 2.1\nclass K\n").unwrap();
            input
        });

        let roots = staged_roots(&inputs, &dir.path().join("work"));

        assert_eq!(roots.len(), 2);
        assert_ne!(roots[0].1, roots[1].1);
    }

    /// javac reads a source by its own `-encoding`, so bytes that are no
    /// UTF-8 are its to judge, and a directory named like a source is none.
    #[test]
    fn a_source_is_staged_as_its_bytes_and_a_directory_is_no_source() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in");
        fs::create_dir_all(input.join("Pack.java")).unwrap();
        fs::write(input.join("A.java"), b"class A { char c = '\xe9'; }\n").unwrap();
        let work = dir.path().join("work");

        let staged = stage_inputs(&[input], &work, false).unwrap();

        assert_eq!(staged.len(), 1);
        let copy = fs::read(&staged[0].path).unwrap();
        assert_eq!(copy, b"class A { char c = '\xe9'; }\n");
    }

    /// The generated model states the current version and its module edge
    /// completeness, so no fallback for an older model has to fill them in.
    #[test]
    fn the_generated_model_states_the_current_version_and_edge_completeness() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("src");
        let project = Project {
            dir: dir.path(),
            modules: vec![Module {
                root: &root,
                language_version: None,
                stdlib: None,
                files: Vec::new(),
            }],
        };

        write_project(&project, "").unwrap();

        // The file as written: the loader brings an older version up to date.
        let text = fs::read_to_string(dir.path().join(".vlie/project.json")).unwrap();
        let config: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            (&config["version"], &config["module_edges_complete"]),
            (
                &serde_json::json!(PROJECT_CONFIG_VERSION),
                &serde_json::json!(true)
            )
        );
    }
}
