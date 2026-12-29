// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maven annotation-processor compilation, build-freshness checks, and nested
//! module packaging.

use std::path::{Path, PathBuf};
use std::process::Command;

use rustc_hash::FxHashMap;

use super::super::capture::CaptureKit;
use super::super::config::ProjectConfig;
use super::super::options::{BuildTool, SyncError, SyncOptions};
use super::super::{ensure_workspace_trusted, tool};
use super::compiler::JavaLevel;
use super::pom::{ReactorProject, reactor_member};
use super::recovery::{RecoveredClasspaths, reactor_plugin_coordinates, uses_reactor_plugin};
use super::toolchain::{HostJdk, Toolchains, same_directory};
use super::{NO_BUILD_CACHE, VERIFICATION_SKIPS, find_maven, maven_run};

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
    mvn: &Path,
    root: &Path,
    reactor: &[ReactorProject],
    classpaths: &RecoveredClasspaths,
    host: &HostJdk,
    toolchains: &Toolchains,
    options: &SyncOptions,
) -> Result<Vec<ProcessorRun>, SyncError> {
    let mut archives = FxHashMap::default();
    let reactor_plugin_coords = reactor_plugin_coordinates(reactor);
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
                runs_processor_in_reactor(level, entries.as_deref(), reactor, &mut archives)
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
    let unbuilt: Vec<usize> = processing
        .iter()
        .copied()
        .filter(|&index| {
            let project = &reactor[index];
            !built_since_last_change(&project.dir, &project.build_dir, &input_roots(project))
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
                    |d| d.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/"),
                )
            })
            .collect();
        args.extend(["-pl".to_string(), dirs.join(","), "-am".to_string()]);
    }
    let kit = if uses_custom_toolchain {
        None
    } else {
        host_kit(host, root, options)
    };
    let run = |args: &[String]| {
        let mut cmd = Command::new(mvn);
        maven_run(captured(&mut cmd, kit.as_ref()), args, root, options)
    };
    let started = std::time::Instant::now();
    let output = run(&args)?;
    let failed = tool::maven_failure(&output).is_some();
    let fallback = (failed && reactor.len() > 1).then(|| {
        let mut fallback_args = args.clone();
        fallback_args[0] = "compile".to_string();
        run(&fallback_args).and_then(|o| match tool::maven_failure(&o) {
            None => Ok(()),
            Some(error) => Err(SyncError::MavenFailed(error)),
        })
    });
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
        if let Some((sibling, _)) = reactor_member(reactor, Path::new(entry))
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
fn host_kit(host: &HostJdk, root: &Path, options: &SyncOptions) -> Option<CaptureKit> {
    let kit = options.capture.as_ref()?;
    let Some(home) = host
        .home
        .as_deref()
        .filter(|home| !same_directory(home, &kit.jdk))
    else {
        return Some(kit.clone());
    };
    let own = kit.for_jdk(home);
    if own.is_none() {
        kit.record_off(&format!(
            "the capture plugin didn't build with the JDK at {}, which compiles {}",
            home.display(),
            root.display()
        ));
    }
    own
}

fn captured<'c>(command: &'c mut Command, kit: Option<&CaptureKit>) -> &'c mut Command {
    if let Some(kit) = kit {
        kit.apply(command);
        command.args(kit.maven_args());
    }
    command
}

pub(super) fn built_since_last_change(dir: &Path, build_dir: &Path, roots: &[PathBuf]) -> bool {
    let resolved_build_dir = super::super::build_inputs::resolved(build_dir);
    let mut inputs: Vec<PathBuf> = roots
        .iter()
        .filter(|p| {
            !p.starts_with(build_dir)
                && !super::super::build_inputs::resolved(p).starts_with(&resolved_build_dir)
        })
        .cloned()
        .collect();
    if inputs.is_empty() {
        inputs.push(dir.join("src"));
    }
    let Some(newest_input) = std::iter::once(dir.join("pom.xml"))
        .chain(crate::config::find_config_file(dir))
        .chain(inputs)
        .filter_map(|p| newest_modified(&p))
        .max()
    else {
        return false;
    };
    COMPILE_RECORDS.iter().all(|record| {
        std::fs::metadata(build_dir.join(record))
            .and_then(|m| m.modified())
            .is_ok_and(|recorded| recorded > newest_input)
    })
}

fn input_roots(project: &ReactorProject) -> Vec<PathBuf> {
    project
        .roots
        .iter()
        .map(|r| PathBuf::from(&r.path))
        .collect()
}

pub(super) fn previous_roots(root: &Path) -> Vec<PathBuf> {
    let Ok(text) = std::fs::read_to_string(root.join(".vlie/project.json")) else {
        return Vec::new();
    };
    let Ok(config) = serde_json::from_str::<ProjectConfig>(&text) else {
        return Vec::new();
    };
    config
        .modules
        .iter()
        .filter(|m| m.path.as_deref().is_none_or(|p| p == "."))
        .flat_map(|m| &m.source_roots)
        .filter(|r| !r.generated)
        .map(|r| root.join(&r.path))
        .collect()
}

fn newest_modified(path: &Path) -> Option<std::time::SystemTime> {
    let meta = std::fs::metadata(path).ok()?;
    let own = meta.modified().ok()?;
    if !meta.is_dir() {
        return Some(own);
    }
    std::fs::read_dir(path)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| newest_modified(&entry.path()))
        .chain(std::iter::once(own))
        .max()
}

pub(in crate::sync) fn package_modules(
    root: &Path,
    modules: &[String],
    nested: &str,
    options: &SyncOptions,
) -> Result<(), SyncError> {
    if ensure_workspace_trusted(root, options, "Maven").is_err() {
        return Ok(());
    }
    let mvn = match find_maven(root) {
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
}
