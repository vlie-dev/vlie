// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maven annotation-processor compilation, build-freshness checks, and nested
//! module packaging.

use std::path::{Path, PathBuf};
use std::process::Command;

use rustc_hash::{FxHashMap, FxHashSet};

use super::compiler::JavaLevel;
use super::pom::{ReactorIndex, ReactorProject};
use super::reactor::{PomModule, reactor_poms};
use super::recovery::{RecoveredClasspaths, reactor_plugin_coordinates, uses_reactor_plugin};
use super::toolchain::{HostJdk, LocalRepository, Toolchains};
use super::{NO_BUILD_CACHE, VERIFICATION_SKIPS, find_maven, maven_run};
use vlie_sync_core::capture::{self, CaptureKit, KitError};
use vlie_sync_core::config::{ProjectConfig, SourceRootConfig};
use vlie_sync_core::model_file::load_project_config;
use vlie_sync_core::nested::nested_build_roots;
use vlie_sync_core::options::{BuildTool, SyncError, SyncOptions};
use vlie_sync_core::{ensure_workspace_trusted, tool};

pub(super) const COMPILE_RECORDS: [&str; 2] = [
    "maven-status/maven-compiler-plugin/compile/default-compile/inputFiles.lst",
    "maven-status/maven-compiler-plugin/testCompile/default-testCompile/inputFiles.lst",
];

pub(super) enum BuildPhase {
    Skipped(&'static str),
    Ran {
        goal: &'static str,
        failed: bool,
        fallback: Option<bool>,
        seconds: f64,
    },
}

pub(super) fn build_phase_line(phase: &BuildPhase) -> String {
    match phase {
        BuildPhase::Skipped(reason) => format!("Maven build phase: skipped, {reason}"),
        BuildPhase::Ran {
            goal,
            failed,
            fallback,
            seconds,
        } => {
            let outcome = |failed: bool| if failed { " (failed)" } else { "" };
            let then = match fallback {
                None => String::new(),
                Some(succeeded) => format!(
                    " then compile ({})",
                    if *succeeded { "succeeded" } else { "failed" }
                ),
            };
            format!(
                "Maven build phase: ran {goal}{}{then}, {seconds:.1} s",
                outcome(*failed)
            )
        }
    }
}

/// Java processor participation and verified compile phases of one module.
/// The test-compile fallback proves main compilation only.
pub(super) struct ProcessorRun {
    pub(super) defaults: [bool; 2],
    pub(super) extras: Vec<bool>,
    pub(super) verified: [bool; 2],
}

pub(super) fn compile_processors(
    local: &LocalRepository,
    reactor: &[ReactorProject],
    classpaths: &RecoveredClasspaths,
    host: &HostJdk,
    toolchains: &Toolchains,
) -> Result<Vec<ProcessorRun>, SyncError> {
    let (mvn, root, options) = (local.mvn, local.root, local.options);
    let mut archives = FxHashMap::default();
    let reactor_plugin_coords = reactor_plugin_coordinates(reactor);
    let reactor_index = ReactorIndex::new(reactor);
    let mut states: Vec<ProcessorRun> = reactor
        .iter()
        .enumerate()
        .map(|(index, project)| {
            let mut processor = |level: &JavaLevel, test: bool| {
                let entries = if test {
                    &classpaths.test[index]
                } else {
                    &classpaths.compile[index]
                };
                runs_processor_in_reactor(
                    level,
                    entries.as_deref(),
                    reactor,
                    &reactor_index,
                    local.evaluated_path(),
                    &mut archives,
                )
            };
            ProcessorRun {
                defaults: [
                    processor(&project.level, false),
                    processor(&project.test_level, true),
                ],
                extras: project
                    .extra_executions
                    .iter()
                    .map(|extra| processor(&extra.level, extra.is_test))
                    .collect(),
                verified: [false; 2],
            }
        })
        .collect();
    let processing: Vec<usize> = reactor
        .iter()
        .zip(&states)
        .enumerate()
        .filter(|(_, (project, state))| {
            !project.companion_compilers.is_empty()
                || uses_reactor_plugin(project, &reactor_plugin_coords)
                || state.defaults.contains(&true)
                || state.extras.contains(&true)
        })
        .map(|(index, _)| index)
        .collect();
    let poms = reactor_poms(root);
    let mut poms_by_dir: FxHashMap<&Path, Vec<PathBuf>> = FxHashMap::default();
    for m in &poms {
        poms_by_dir
            .entry(m.dir.as_path())
            .or_default()
            .push(m.pom.clone());
    }
    let rebuild_processors = options.build || options.resync;
    let unbuilt: Vec<usize> = processing
        .iter()
        .copied()
        .filter(|&index| {
            if rebuild_processors {
                return true;
            }
            let project = &reactor[index];
            let listed = poms_by_dir
                .get(project.dir.as_path())
                .map_or(&[][..], Vec::as_slice);
            !built_since_last_change(
                &project.dir,
                &project.build_dir,
                &project.roots,
                listed,
                None,
            )
        })
        .collect();
    if !options.build && unbuilt.is_empty() {
        let reason = if processing.is_empty() {
            "no annotation processor"
        } else {
            "built since the last change"
        };
        options.report_info(&build_phase_line(&BuildPhase::Skipped(reason)));
        return Ok(states);
    }
    let needs_package = reactor.iter().any(|p| p.shaded_or_plugin)
        && (reactor.iter().any(|p| p.declares_source_processor)
            || processing
                .iter()
                .any(|&index| uses_reactor_plugin(&reactor[index], &reactor_plugin_coords)));
    let goal = if needs_package {
        "package"
    } else {
        "test-compile"
    };
    let uses_custom_toolchain = reactor
        .iter()
        .flat_map(|p| p.toolchains.iter().flatten())
        .any(|spec| host.differs_for(spec, toolchains));
    let mut args = vec![
        goal.to_string(),
        "-DskipTests".to_string(),
        "-Dmaven.javadoc.skip=true".to_string(),
        NO_BUILD_CACHE.to_string(),
        "-fae".to_string(),
        "-q".to_string(),
    ];
    args.extend(VERIFICATION_SKIPS.iter().map(|s| (*s).to_string()));
    if !options.build && reactor.len() > 1 {
        let dirs: Vec<String> = unbuilt
            .iter()
            .map(|&index| {
                reactor[index].dir.strip_prefix(root).map_or_else(
                    |_| ".".into(),
                    |d| {
                        let s = d.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/");
                        if s.is_empty() { ".".into() } else { s }
                    },
                )
            })
            .collect();
        args.extend(["-pl".to_string(), dirs.join(","), "-am".to_string()]);
    }
    let kit = if uses_custom_toolchain {
        None
    } else {
        host_kit(host, root, options)?
    };
    if let Some(kit) = &kit {
        if let Some(capture_args) = kit.maven_args() {
            args.extend(capture_args);
        } else {
            kit.record_off("the per-sync Maven compiler launcher could not be written");
        }
    }
    let run = |args: &[String]| maven_run(&mut Command::new(mvn), args, root, options);
    let started = std::time::Instant::now();
    let output = run(&args)?;
    let failed = tool::maven_failure(&output).is_some();
    let captured = kit.as_ref().map(CaptureKit::held);
    let fallback = (failed && reactor.len() > 1).then(|| {
        let mut fallback_args = args.clone();
        fallback_args[0] = "compile".to_string();
        run(&fallback_args).and_then(|o| match tool::maven_failure(&o) {
            None => Ok(()),
            Some(error) => Err(SyncError::MavenFailed(error)),
        })
    });
    if fallback.is_some()
        && let (Some(kit), Some(captured)) = (&kit, &captured)
    {
        capture::drop_recompiled(kit, captured);
    }
    if let Some(Err(error)) = &fallback
        && error.ends_sync()
    {
        return fallback.transpose().map(|_| states);
    }
    options.report_info(&build_phase_line(&BuildPhase::Ran {
        goal,
        failed,
        fallback: fallback.as_ref().map(Result::is_ok),
        seconds: started.elapsed().as_secs_f64(),
    }));
    let still_failed = match &fallback {
        None => failed.then(|| String::from_utf8_lossy(&output.stderr).into_owned()),
        Some(result) => result.as_ref().err().map(ToString::to_string),
    };
    if let Some(stderr) = still_failed
        && options.verbose
    {
        let ran = if fallback.is_some() {
            format!("{goal} and compile")
        } else {
            goal.to_string()
        };
        tracing::warn!(%ran, %stderr, "generated sources may be incomplete");
    }
    let verified = [
        !failed || fallback.as_ref().is_some_and(Result::is_ok),
        !failed,
    ];
    if options.build || reactor.len() == 1 {
        for state in &mut states {
            state.verified = verified;
        }
    } else {
        for index in unbuilt {
            states[index].verified = verified;
        }
    }
    Ok(states)
}

pub(super) fn runs_processor_in_reactor(
    level: &JavaLevel,
    classpath: Option<&[String]>,
    reactor: &[ReactorProject],
    reactor_index: &ReactorIndex<'_>,
    repository: Option<&Path>,
    archives: &mut FxHashMap<String, bool>,
) -> bool {
    let args: Vec<&String> = level.options.iter().chain(&level.args).collect();
    if args
        .iter()
        .rev()
        .find(|a| a.starts_with("-proc:"))
        .is_some_and(|a| *a == "-proc:none")
    {
        return false;
    }
    if !level.processor_path.is_empty() {
        return true;
    }
    let named = [
        "-processor",
        "-processorpath",
        "--processor-path",
        "--processor-module-path",
        "-proc:full",
        "-proc:only",
    ];
    if args.iter().any(|a| named.contains(&a.as_str())) {
        return true;
    }
    let reactor_has_source_processor = reactor.iter().any(|p| p.declares_source_processor);
    classpath.into_iter().flatten().any(|entry| {
        if let Some((sibling, _)) = reactor_index.lookup(reactor, Path::new(entry), repository)
            && (reactor[sibling].declares_source_processor
                || (reactor_has_source_processor && reactor[sibling].shaded_or_plugin))
        {
            return true;
        }
        *archives
            .entry(entry.clone())
            .or_insert_with(|| declares_processor(Path::new(entry)))
    })
}

fn declares_processor(path: &Path) -> bool {
    const SERVICE: &str = "META-INF/services/javax.annotation.processing.Processor";
    if path.is_dir() {
        return path.join(SERVICE).is_file();
    }
    std::fs::File::open(path)
        .ok()
        .and_then(|file| zip::ZipArchive::new(file).ok())
        .is_some_and(|mut archive| archive.by_name(SERVICE).is_ok())
}

/// The capture kit that runs the javac of `host`, the JDK the build at
/// `root` runs on. A nested build may run on another JDK than the one the
/// sync's kit was built with; when no kit can be built with it, the build
/// compiles uncaptured and the capture records why.
///
/// # Errors
///
/// [`SyncError::Cancelled`] when the sync is canceled while a kit is built.
fn host_kit(
    host: &HostJdk,
    root: &Path,
    options: &SyncOptions,
) -> Result<Option<CaptureKit>, SyncError> {
    let Some(kit) = &options.capture else {
        return Ok(None);
    };
    let Some(home) = host.home.as_deref() else {
        return Ok(Some(kit.clone()));
    };
    match kit.for_jdk(home, options) {
        Ok(kit) => Ok(Some(kit)),
        Err(KitError::Cancelled) => Err(SyncError::Cancelled),
        Err(error) => {
            kit.record_off(&format!(
                "{error}, so what Maven compiles at {} isn't captured",
                root.display()
            ));
            Ok(None)
        }
    }
}

/// Whether both compile records under `build_dir` are newer than the POM,
/// the configuration, the source `roots` and the `other_inputs` of the
/// module at `dir`. `maven-compiler-plugin` writes no test record where
/// there is nothing to compile, so a module whose known `roots` show no test
/// directory owes the main record alone.
fn built_since_last_change(
    dir: &Path,
    build_dir: &Path,
    roots: &[SourceRootConfig],
    other_inputs: &[PathBuf],
    shared_newest: Option<std::time::SystemTime>,
) -> bool {
    let resolved_build_dir = vlie_sync_inputs::build_inputs::resolved(build_dir);
    let mut inputs: Vec<PathBuf> = roots
        .iter()
        .map(|r| PathBuf::from(&r.path))
        .filter(|p| {
            !p.starts_with(build_dir)
                && !vlie_sync_inputs::build_inputs::resolved(p).starts_with(&resolved_build_dir)
                && !other_inputs.iter().any(|other| p.starts_with(other))
        })
        .collect();
    if inputs.is_empty()
        && !other_inputs
            .iter()
            .any(|other| dir.join("src").starts_with(other))
    {
        inputs.push(dir.join("src"));
    }
    let Some(newest_input) = std::iter::once(dir.join("pom.xml"))
        .chain(vlie_project_model::config::find_config_file(dir))
        .chain(inputs)
        .chain(other_inputs.iter().cloned())
        .filter_map(|p| newest_modified(&p))
        .chain(shared_newest)
        .max()
    else {
        return false;
    };
    let tests = roots.is_empty()
        || dir.join("src/test").is_dir()
        || roots
            .iter()
            .any(|r| r.kind == "test" && !r.generated && Path::new(&r.path).is_dir());
    let owed = if tests { COMPILE_RECORDS.len() } else { 1 };
    COMPILE_RECORDS.iter().take(owed).all(|record| {
        std::fs::metadata(build_dir.join(record))
            .and_then(|m| m.modified())
            .is_ok_and(|recorded| recorded > newest_input)
    })
}

/// The lifecycle the model run of a Maven build starts.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum ModelLifecycle {
    /// Every plugin execution up to `process-test-sources` (`REQ-9511`).
    Generate,
    /// Up to `compile`, without compiling the main sources: the reactor is
    /// unchanged, and Maven resolves a module's dependency on a sibling only
    /// once the sibling's `compile` phase ran (`REQ-9523`).
    ResolveSiblings,
    /// No phase: everything is built and no module depends on another.
    Skip,
}

/// The lifecycle the model run at `root`, which must be canonical, needs,
/// judged from the model the previous sync wrote and file times.
pub(super) fn model_lifecycle(root: &Path) -> ModelLifecycle {
    let reactor = reactor_poms(root);
    let previous = previous_reactor(root, &reactor);
    // Declared generator output the last sync found missing is not built,
    // whatever the compile records say.
    if previous
        .as_ref()
        .is_some_and(|p| p.generated_sources_incomplete)
    {
        return ModelLifecycle::Generate;
    }
    let single = reactor.len() == 1;
    // A lone module needs no earlier model: its layout is Maven's default,
    // and it has no sibling to know of.
    if !single && !previous.as_ref().is_some_and(|p| p.describes_reactor) {
        return ModelLifecycle::Generate;
    }
    // An aggregator's POM, the root's included, configures the modules below
    // it, so it is an input of each. Compute their max mtime once across all modules.
    let shared_newest = reactor
        .iter()
        .filter(|m| m.aggregator || m.path == ".")
        .filter_map(|m| newest_modified(&m.pom))
        .max();
    let compiled: Vec<&PomModule> = reactor.iter().filter(|m| single || !m.aggregator).collect();
    let built = !compiled.is_empty()
        && compiled.iter().all(|module| {
            let known = previous
                .as_ref()
                .and_then(|p| p.modules.get(module.path.as_str()));
            let build_dir = known
                .and_then(|m| m.build_dir.clone())
                .or_else(|| single.then(|| module.dir.join("target")));
            let roots = known.map_or(&[][..], |m| &m.roots);
            // A reactor may list a POM file of any name, and generators read
            // inputs beside the source roots (`.proto` files, templates).
            let others = [module.pom.clone(), module.dir.join("src")];
            build_dir.is_some_and(|build_dir| {
                built_since_last_change(&module.dir, &build_dir, roots, &others, shared_newest)
            })
        });
    if !built {
        ModelLifecycle::Generate
    } else if previous.is_some_and(|p| p.sibling_dependencies) {
        ModelLifecycle::ResolveSiblings
    } else {
        ModelLifecycle::Skip
    }
}

struct PreviousModule {
    /// The parent of the class output directory the model records.
    build_dir: Option<PathBuf>,
    /// The non-generated source roots, as absolute paths.
    roots: Vec<SourceRootConfig>,
}

struct PreviousReactor {
    modules: FxHashMap<String, PreviousModule>,
    sibling_dependencies: bool,
    /// Whether the model lists the reactor's module set with every module
    /// edge, and no build of a module failed.
    describes_reactor: bool,
    generated_sources_incomplete: bool,
}

/// The modules of `reactor` as `.vlie/project.json` last described them,
/// the modules of builds nested under `root` aside. `None` when there is no
/// Maven model. What a model records of a module's inputs holds however
/// little it knows of the reactor.
fn previous_reactor(root: &Path, reactor: &[PomModule]) -> Option<PreviousReactor> {
    let mut config: ProjectConfig = load_project_config(root).ok()??;
    if config.build_system.as_deref() != Some("maven") {
        return None;
    }
    let paths: FxHashSet<&str> = reactor.iter().map(|m| m.path.as_str()).collect();
    let (modules, others): (Vec<_>, Vec<_>) = std::mem::take(&mut config.modules)
        .into_iter()
        .partition(|m| m.path.as_deref().is_some_and(|p| paths.contains(p)));
    config.modules = modules;
    let only_nested = others.is_empty() || {
        let nested = nested_build_roots(root, &config);
        others.iter().all(|module| {
            module.path.as_deref().is_some_and(|path| {
                let dir = root.join(path);
                nested.iter().any(|build| dir.starts_with(build))
            })
        })
    };
    let complete = config.module_deps_complete()
        && !config
            .failed_builds
            .iter()
            .any(|failed| paths.contains(failed.path.as_str()));
    let generated_sources_incomplete = config
        .modules
        .iter()
        .flat_map(|m| &m.compilations)
        .any(|c| c.generated_sources_incomplete);
    let ids: FxHashSet<&str> = config.modules.iter().map(|m| m.id.as_str()).collect();
    let sibling_dependencies = config.modules.iter().any(|module| {
        module
            .module_deps
            .iter()
            .any(|d| d.id != module.id && ids.contains(d.id.as_str()))
    });
    let modules: FxHashMap<String, PreviousModule> = config
        .modules
        .iter()
        .filter_map(|module| {
            let compilations = &module.compilations;
            let output = ["main", "test"].iter().find_map(|name| {
                compilations
                    .iter()
                    .find(|c| c.name == *name)?
                    .java_output
                    .as_deref()
            });
            let previous = PreviousModule {
                build_dir: output.and_then(|o| root.join(o).parent().map(Path::to_path_buf)),
                roots: module
                    .source_roots
                    .iter()
                    .filter(|r| !r.generated)
                    .map(|r| SourceRootConfig {
                        path: root.join(&r.path).to_string_lossy().into_owned(),
                        ..r.clone()
                    })
                    .collect(),
            };
            Some((module.path.clone()?, previous))
        })
        .collect();
    Some(PreviousReactor {
        describes_reactor: only_nested && complete && modules.len() == paths.len(),
        modules,
        sibling_dependencies,
        generated_sources_incomplete,
    })
}

fn newest_modified(path: &Path) -> Option<std::time::SystemTime> {
    let meta = std::fs::metadata(path).ok()?;
    let own = meta.modified().ok()?;
    if !meta.is_dir() {
        return Some(own);
    }
    let mut max_time = own;
    let mut visited: rustc_hash::FxHashSet<PathBuf> = rustc_hash::FxHashSet::default();
    if let Ok(canon) = std::fs::canonicalize(path) {
        visited.insert(canon);
    }
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let child = entry.path();
            let Ok(child_meta) = std::fs::metadata(&child) else {
                continue;
            };
            if let Ok(t) = child_meta.modified() {
                max_time = max_time.max(t);
            }
            if child_meta.is_dir() {
                let Ok(canon) = std::fs::canonicalize(&child) else {
                    continue;
                };
                if visited.insert(canon) {
                    stack.push(child);
                }
            }
        }
    }
    Some(max_time)
}

pub fn package_modules(
    root: &Path,
    modules: &[String],
    nested: &str,
    options: &SyncOptions,
) -> Result<(), SyncError> {
    if ensure_workspace_trusted(root, options, "Maven").is_err() {
        return Ok(());
    }
    let mvn = match find_maven(root, options) {
        Ok(mvn) => mvn,
        Err(e) => {
            options.report_warn(&format!(
                "Warning: {} weren't packaged for the nested build in {nested}: {e}",
                modules.join(", ")
            ));
            return Ok(());
        }
    };
    let mut args = vec![
        "package".to_string(),
        "-DskipTests".to_string(),
        "-Dmaven.javadoc.skip=true".to_string(),
        NO_BUILD_CACHE.to_string(),
        "-pl".to_string(),
        modules.join(","),
        "-am".to_string(),
        "-q".to_string(),
    ];
    args.extend(VERIFICATION_SKIPS.iter().map(|s| (*s).to_string()));
    let failure = match maven_run(&mut Command::new(mvn), &args, root, options) {
        Ok(output) if output.status.success() => return Ok(()),
        Ok(output) => tool::error_lines(BuildTool::Maven, &output),
        Err(e) if e.ends_sync() => return Err(e),
        Err(e) => e.to_string(),
    };
    options.report_warn(&format!(
        "Warning: packaging {} for the nested build in {nested} failed, so it may not find their jars: {failure}",
        modules.join(", ")
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_phase_line_formats_skipped_and_fallback_outcomes() {
        assert_eq!(
            build_phase_line(&BuildPhase::Skipped("no annotation processor")),
            "Maven build phase: skipped, no annotation processor"
        );
        assert_eq!(
            build_phase_line(&BuildPhase::Ran {
                goal: "test-compile",
                failed: true,
                fallback: Some(true),
                seconds: 12.34,
            }),
            "Maven build phase: ran test-compile (failed) then compile (succeeded), 12.3 s"
        );
    }

    #[cfg(unix)]
    #[test]
    fn newest_modified_does_not_recurse_on_cyclic_directory_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("src");
        let linked_target = dir.path().join("external");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&linked_target).unwrap();
        std::fs::write(sub.join("A.java"), "class A {}").unwrap();
        std::os::unix::fs::symlink(&sub, sub.join("loop")).unwrap();
        std::os::unix::fs::symlink(&linked_target, sub.join("linked")).unwrap();

        let before = newest_modified(&sub).unwrap();
        let future = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        let ext_file = linked_target.join("B.java");
        std::fs::write(&ext_file, "class B {}").unwrap();
        let f = std::fs::File::options()
            .write(true)
            .open(&ext_file)
            .unwrap();
        f.set_modified(future).unwrap();

        let after = newest_modified(&sub).unwrap();
        assert!(
            after > before,
            "non-cyclic symlinked source directory must still be walked: before={before:?} after={after:?}"
        );
    }
}
