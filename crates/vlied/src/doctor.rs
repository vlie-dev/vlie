// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A read-only report over workspace and tool discovery.

use std::io::{self, Write};
use std::path::Path;

use serde::Serialize;
use serde_json::{Value, json};
use vlie::cli::OutputFormat;
use vlie_project::Freshness;
use vlie_project::sync::{Launcher, LauncherInspection, LauncherJvm, ModelInspection};
use vlie_project::{BuildSystem, ProjectConfig};
use vlie_stubs::{JdkSource, check_jdk_readable, inspect_jdk};

use crate::project_cli::{format_error_chain, plain, report_failure};

#[derive(Copy, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Ok,
    Warning,
    Error,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

#[derive(Serialize)]
struct Section {
    status: Status,
    summary: &'static str,
    hint: Option<&'static str>,
    #[serde(flatten)]
    details: Value,
}

impl Section {
    fn new(
        status: Status,
        summary: &'static str,
        hint: Option<&'static str>,
        details: Value,
    ) -> Self {
        Self {
            status,
            summary,
            hint,
            details,
        }
    }

    fn write_text(&self, out: &mut impl Write, title: &str) -> io::Result<()> {
        writeln!(out, "{title} [{}] {}", self.status.label(), self.summary)?;
        if let Some(fields) = self.details.as_object() {
            for (key, value) in fields {
                if key == "writer_version" && value.is_null() {
                    writeln!(out, "  writer version: unknown")?;
                } else if key == "address" && value.is_null() {
                    writeln!(out, "  address: local")?;
                } else if !value.is_null() {
                    let display = value
                        .as_str()
                        .map_or_else(|| value.to_string(), str::to_owned);
                    writeln!(out, "  {}: {}", key.replace('_', " "), plain(&display))?;
                }
            }
        }
        if let Some(hint) = self.hint {
            writeln!(out, "  Fix: {hint}")?;
        }
        Ok(())
    }
}

#[derive(Serialize)]
struct Report {
    workspace: String,
    analysis_jdk: Section,
    sync_jdk: Section,
    kotlin_stdlib: Section,
    build_tool: Section,
    network: Section,
    trust: Section,
    model: Section,
    workspace_store: Section,
    library_store: Section,
    configuration: Section,
    daemon: Section,
}

impl Report {
    fn inspect(root: &Path, config: Option<&Path>, discovery: &JdkDiscovery) -> Self {
        let model = vlie_project::sync::inspect_model(root);
        let published = model.model.as_ref().ok().and_then(Option::as_ref);
        let launcher = vlie_project::sync::inspect_launcher(root, published);
        let (analysis_jdk, origin) = (discovery.analysis)(root);
        let jvm = (discovery.launcher)(root, launcher.system);
        let conventions = vlie_project::detect_project(root);
        let fingerprint =
            vlie_project::workspace_model_fingerprint(root, published, conventions.as_ref());
        let stdlib = vlie_stubs::detect_kotlin_stdlib();
        let workspace_cache = vlie_def::persist::workspace_store_dir_for_toolchain(
            root,
            fingerprint,
            analysis_jdk.path(),
            stdlib.as_deref(),
        );
        let network = network(root, launcher.system);
        Self {
            workspace: path_text(root),
            analysis_jdk: analysis_platform(&analysis_jdk, origin),
            sync_jdk: sync_platform(jvm),
            kotlin_stdlib: kotlin_stdlib(published, stdlib.as_deref()),
            build_tool: build_tool(launcher),
            network,
            trust: trust(root),
            model: model_section(&model),
            workspace_store: workspace_store(
                &workspace_cache,
                platform_default_unconfirmed(origin),
            ),
            library_store: store(&vlie_stubs::default_cache_dir(None)),
            configuration: configuration(root, config),
            daemon: daemon_configuration(),
        }
    }

    fn write_text(&self, mut out: impl Write) -> io::Result<()> {
        writeln!(out, "Workspace: {}", plain(&self.workspace))?;
        for (title, section) in [
            ("Analysis JDK", &self.analysis_jdk),
            ("Sync JDK", &self.sync_jdk),
            ("Kotlin stdlib", &self.kotlin_stdlib),
            ("Build tool", &self.build_tool),
            ("Downloads", &self.network),
            ("Workspace trust", &self.trust),
            ("Model", &self.model),
            ("Workspace store", &self.workspace_store),
            ("Shared library store", &self.library_store),
            ("Configuration", &self.configuration),
            ("Daemon configuration", &self.daemon),
        ] {
            writeln!(out)?;
            section.write_text(&mut out, title)?;
        }
        Ok(())
    }
}

struct JdkDiscovery {
    analysis: fn(&Path) -> (JdkSource, Option<&'static str>),
    launcher: fn(&Path, BuildSystem) -> LauncherJvm,
}

/// Print a report for an existing workspace. The exit status describes
/// whether the report could be produced.
pub(crate) fn run(project: &Path, config: Option<&Path>, format: OutputFormat) -> i32 {
    let root = match project.canonicalize() {
        Ok(root) if root.is_dir() => root,
        Ok(_) => return report_failure(format!("{} is not a directory", project.display())),
        Err(error) => {
            return report_failure(format!("cannot resolve {}: {error}", project.display()));
        }
    };
    let discovery = JdkDiscovery {
        analysis: |_| inspect_jdk(),
        launcher: vlie_project::sync::inspect_launcher_jvm,
    };
    match write_report(&root, config, format, &discovery, io::stdout().lock()) {
        Ok(()) => 0,
        Err(error) => report_failure(error),
    }
}

fn write_report(
    root: &Path,
    config: Option<&Path>,
    format: OutputFormat,
    discovery: &JdkDiscovery,
    mut out: impl Write,
) -> io::Result<()> {
    let report = Report::inspect(root, config, discovery);
    if format == OutputFormat::Json {
        serde_json::to_writer_pretty(&mut out, &report).map_err(io::Error::other)?;
        writeln!(out)?;
    } else {
        report.write_text(&mut out)?;
    }
    out.flush()
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn platform_default_unconfirmed(origin: Option<&str>) -> bool {
    cfg!(target_os = "macos") && origin != Some("JAVA_HOME")
}

fn analysis_platform(jdk: &JdkSource, origin: Option<&str>) -> Section {
    let path = jdk.path().map(path_text);
    let platform_default_unconfirmed = platform_default_unconfirmed(origin);
    let details = json!({
        "path": path, "origin": origin,
        "platform_default_unconfirmed": platform_default_unconfirmed,
    });
    let hint = Some("Set JAVA_HOME to a JDK with a readable runtime image.");
    if !jdk.is_known() {
        return Section::new(Status::Error, "No analysis JDK found.", hint, details);
    }
    if let Err(error) = check_jdk_readable(jdk) {
        let mut details = details;
        if let Some(map) = details.as_object_mut() {
            map.insert("error".into(), json!(error.to_string()));
        }
        return Section::new(
            Status::Error,
            "Analysis JDK image is unreadable.",
            hint,
            details,
        );
    }
    Section::new(Status::Ok, "Analysis JDK found.", None, details)
}

fn sync_platform(jvm: LauncherJvm) -> Section {
    let (status, summary, path, launcher) = match jvm {
        LauncherJvm::Found { home, java } => (
            Status::Ok,
            "Initial build launcher JVM found.",
            Some(home),
            Some(java),
        ),
        LauncherJvm::InvalidHome(home) => (
            Status::Error,
            "JAVA_HOME has no launchable Java executable.",
            Some(home),
            None,
        ),
        LauncherJvm::Unresolved(path) => (
            Status::Warning,
            "The Java launcher needs execution to resolve its JVM.",
            None,
            Some(path),
        ),
        LauncherJvm::Missing => (
            Status::Error,
            "No Java executable found for the build launcher.",
            None,
            None,
        ),
    };
    Section::new(
        status,
        summary,
        (!matches!(status, Status::Ok))
            .then_some("Set JAVA_HOME to a JDK with a launchable Java executable."),
        json!({ "path": path.as_deref().map(path_text), "launcher": launcher.as_deref().map(path_text) }),
    )
}

fn kotlin_stdlib(model: Option<&ProjectConfig>, fallback: Option<&Path>) -> Section {
    use vlie_stubs::{StdlibAvailability, inspect_kotlin_stdlib};

    let fallback_status = fallback.map(inspect_kotlin_stdlib);
    let mut model_paths: Vec<_> = model
        .into_iter()
        .flat_map(|model| {
            model
                .jar_pool
                .iter()
                .chain(model.modules.iter().flat_map(|m| &m.dependencies))
        })
        .filter(|dep| dep.group == "org.jetbrains.kotlin" && dep.artifact == "kotlin-stdlib")
        .map(|dep| dep.path.as_str())
        .collect();
    model_paths.sort_unstable();
    model_paths.dedup();
    let model_jars: Vec<_> = model_paths
        .into_iter()
        .map(|path| (path, inspect_kotlin_stdlib(Path::new(path))))
        .collect();
    let label = |availability| match availability {
        StdlibAvailability::Readable => "readable",
        StdlibAvailability::Missing => "missing",
        StdlibAvailability::Unusable => "unusable",
    };
    let details = json!({
        "fallback_path": fallback.map(path_text),
        "fallback_availability": fallback_status.map(label),
        "model_jars": model_jars.iter().map(|(path, availability)| json!({
            "path": path, "availability": label(*availability),
        })).collect::<Vec<_>>(),
    });
    let bad_model = model_jars
        .iter()
        .any(|(_, status)| *status != StdlibAvailability::Readable);
    let (status, summary, hint) = if fallback_status == Some(StdlibAvailability::Unusable) {
        (
            Status::Error,
            "Fallback Kotlin stdlib is unusable.",
            Some("Set KOTLIN_STDLIB to a readable Kotlin stdlib JAR."),
        )
    } else if bad_model {
        (
            Status::Warning,
            "A model Kotlin stdlib is missing or unusable.",
            Some("Run vlie sync to refresh dependency paths."),
        )
    } else if fallback_status == Some(StdlibAvailability::Readable) || !model_jars.is_empty() {
        (Status::Ok, "Kotlin stdlib found.", None)
    } else {
        (
            Status::Warning,
            "No Kotlin stdlib found.",
            Some("Set KOTLIN_STDLIB to a kotlin-stdlib JAR or sync Kotlin dependencies."),
        )
    };
    Section::new(status, summary, hint, details)
}

/// Which settings file and proxy apply to the build tool's downloads.
fn network(root: &Path, system: BuildSystem) -> Section {
    let tool = match system {
        BuildSystem::Gradle => vlie_project::BuildTool::Gradle,
        BuildSystem::Maven => vlie_project::BuildTool::Maven,
        BuildSystem::Bazel => vlie_project::BuildTool::Bazel,
        BuildSystem::Unknown => {
            return Section::new(Status::Ok, "No build tool downloads.", None, json!({}));
        }
    };
    let environment = vlie_project::SyncEnvironment::of_process();
    let file = vlie_project::settings_file(tool, &environment, root);
    let proxy = vlie_project::tool_proxy(tool, &environment, root);
    let variable = vlie_project::variable_proxy(&environment);
    let details = json!({
        "settings_file": file.as_deref().map(path_text),
        "settings_file_exists": file.as_deref().is_some_and(Path::is_file),
        "proxy": proxy.as_ref().map(|p| p.address.as_str()),
        "proxy_source": proxy.as_ref().map(|p| p.source.as_str()),
        "proxy_variable": variable.as_ref().map(|p| p.address.as_str()),
        "proxy_variable_name": variable.as_ref().map(|p| p.source.as_str()),
    });
    match (proxy, variable, tool) {
        (None, Some(_), vlie_project::BuildTool::Maven | vlie_project::BuildTool::Gradle) => {
            Section::new(
                Status::Warning,
                "A proxy variable is set, but the build tool has no proxy configured.",
                Some(
                    "Set the proxy in the settings file: Maven and Gradle don't read the variable.",
                ),
                details,
            )
        }
        (Some(_), ..) => Section::new(Status::Ok, "A proxy applies.", None, details),
        _ => Section::new(Status::Ok, "No proxy configured.", None, details),
    }
}

fn build_tool(LauncherInspection { system, launcher }: LauncherInspection) -> Section {
    let name = match system {
        BuildSystem::Gradle => Some("gradle"),
        BuildSystem::Maven => Some("maven"),
        BuildSystem::Bazel => Some("bazel"),
        BuildSystem::Unknown => None,
    };
    let (status, summary, hint, wrapper, system_launcher, readiness, error) = match launcher {
        Ok(Some(Launcher::Wrapper {
            path,
            launchable: true,
        })) => (
            Status::Ok,
            "Build wrapper is launchable from disk.",
            None,
            Some(path),
            None,
            "launchable",
            None,
        ),
        Ok(Some(Launcher::Wrapper {
            path,
            launchable: false,
        })) => (
            Status::Error,
            "Build wrapper is not launchable from disk.",
            Some("Restore the wrapper for this platform and its executable permissions."),
            Some(path),
            None,
            "not_launchable",
            None,
        ),
        Ok(Some(Launcher::System(path))) => (
            Status::Ok,
            "System build launcher found on PATH.",
            None,
            None,
            Some(path),
            "launchable",
            None,
        ),
        Ok(None) if name.is_none() => (
            Status::Warning,
            "No Gradle, Maven, or Bazel workspace detected.",
            Some("Point --project at the directory containing the build files."),
            None,
            None,
            "missing",
            None,
        ),
        Ok(None) => (
            Status::Error,
            "No build wrapper or system launcher found.",
            Some("Restore the build wrapper or install the build tool on PATH."),
            None,
            None,
            "missing",
            None,
        ),
        Err(error) => (
            Status::Error,
            "Build wrapper could not be resolved.",
            Some("Check the wrapper path and permissions."),
            None,
            None,
            "unknown",
            Some(error.to_string()),
        ),
    };
    Section::new(
        status,
        summary,
        hint,
        json!({
            "tool": name,
            "wrapper": wrapper.as_deref().map(path_text),
            "system_launcher": system_launcher.as_deref().map(path_text),
            "readiness": readiness,
            "execution_verified": false,
            "error": error,
        }),
    )
}

fn trust(root: &Path) -> Section {
    let config_dir = vlie_common::user_config_dir();
    match vlie_project::trust::inspect_workspace_trust(root, config_dir.as_deref()) {
        Ok((path, trusted)) => {
            let path_on_disk = path.is_file();
            let (status, summary, hint) = if trusted {
                (Status::Ok, "Workspace is trusted.", None)
            } else {
                (
                    Status::Warning,
                    "Workspace is untrusted.",
                    Some("If you trust this workspace, run vlie sync --trust."),
                )
            };
            Section::new(
                status,
                summary,
                hint,
                json!({
                    "trusted": trusted, "path": path_text(&path), "read": path_on_disk,
                }),
            )
        }
        Err(error) => Section::new(
            Status::Error,
            "Workspace trust could not be established.",
            Some("Check the user trust configuration and its location."),
            json!({ "trusted": false, "error": format_error_chain(&error),
                "path": config_dir.map(|dir| path_text(&dir.join(vlie_project::trust::TRUST_FILE_NAME))) }),
        ),
    }
}

fn model_section(inspection: &ModelInspection) -> Section {
    let (status, summary, freshness, hint, error) = match (&inspection.model, &inspection.freshness)
    {
        (Err(error), _) => (
            Status::Error,
            "Model could not be read.",
            "invalid",
            Some("Check .vlie/project.json or regenerate it with vlie sync."),
            Some(format_error_chain(error)),
        ),
        (Ok(None), _) => (
            Status::Warning,
            "No published model.",
            "missing",
            Some("Run vlie sync in a trusted workspace to write the model."),
            None,
        ),
        (_, Some(Freshness::Stale { .. })) => (
            Status::Warning,
            "Model is stale.",
            "stale",
            Some("Run vlie sync in a trusted workspace to refresh the model."),
            None,
        ),
        (Ok(Some(model)), _) if model.from_newer_schema() => (
            Status::Warning,
            "Model uses a newer schema.",
            "current",
            Some("Upgrade Vlie to the model writer's version."),
            None,
        ),
        (Ok(Some(model)), _)
            if !model.failed_builds.is_empty() || inspection.last_sync_failure.is_some() =>
        {
            (
                Status::Warning,
                "Model is current but a build reported a failure.",
                "current",
                Some("Resolve the reported build failures and run vlie sync."),
                None,
            )
        }
        _ => (Status::Ok, "Model is current.", "current", None, None),
    };
    let failed_builds = inspection
        .model
        .as_ref()
        .ok()
        .and_then(Option::as_ref)
        .map_or(&[][..], |model| model.failed_builds.as_slice());
    Section::new(
        status,
        summary,
        hint,
        json!({
            "path": path_text(&inspection.path),
            "freshness": freshness,
            "writer_version": inspection.writer_version,
            "failed_builds": failed_builds,
            "last_sync_failure": inspection.last_sync_failure,
            "error": error,
        }),
    )
}

fn workspace_store(base: &Path, unconfirmed: bool) -> Section {
    let mut section = store(base);
    if let Some(map) = section.details.as_object_mut() {
        map.insert("platform_default_unconfirmed".into(), json!(unconfirmed));
    }
    section
}

fn store(base: &Path) -> Section {
    let path = base.join(format!("format-{}", vlie_store::STORE_FORMAT_VERSION));
    let path_label = path_text(&path);
    match store_size(&path) {
        Ok(Some(size)) => Section::new(
            Status::Ok,
            "Store found.",
            None,
            json!({ "path": path_label, "size_bytes": size }),
        ),
        Ok(None) => Section::new(
            Status::Ok,
            "Store has not been created.",
            None,
            json!({ "path": path_label, "size_bytes": 0 }),
        ),
        Err(error) => Section::new(
            Status::Error,
            "Store size could not be read.",
            Some("Check permissions on the store directory."),
            json!({ "path": path_label, "size_bytes": null, "error": error.to_string() }),
        ),
    }
}

fn store_size(path: &Path) -> io::Result<Option<u64>> {
    match path.metadata() {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    let mut size = 0u64;
    let mut pending = vec![path.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let entries = match dir.read_dir() {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            let kind = match entry.file_type() {
                Ok(kind) => kind,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() {
                match entry.metadata() {
                    Ok(meta) => size = size.saturating_add(meta.len()),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(error),
                }
            }
        }
    }
    Ok(Some(size))
}

fn configuration(root: &Path, explicit: Option<&Path>) -> Section {
    let discovered;
    let path = match explicit {
        Some(path) => path,
        None => {
            discovered = vlie_project::find_config_file(root);
            let Some(path) = discovered.as_deref() else {
                return Section::new(
                    Status::Ok,
                    "Using default configuration.",
                    None,
                    json!({ "path": null }),
                );
            };
            path
        }
    };
    match vlie_project::load(path) {
        Ok(config) if config.daemon_ignored => Section::new(
            Status::Warning,
            "[daemon] in workspace configuration is ignored.",
            Some("Use the user config.toml for daemon settings."),
            json!({ "path": path_text(path) }),
        ),
        Ok(_) => Section::new(
            Status::Ok,
            "Configuration read.",
            None,
            json!({ "path": path_text(path) }),
        ),
        Err(error) => Section::new(
            Status::Error,
            "Configuration could not be loaded.",
            Some("Correct the configuration file or --config path."),
            json!({ "path": path_text(path), "error": format_error_chain(&error) }),
        ),
    }
}

fn daemon_configuration() -> Section {
    let mut warnings = Vec::new();
    let config = vlie_project::config::DaemonConfig::effective(|warning| warnings.push(warning));
    let (filter, notice) = vlie::logging::daemon_filter(config.log_level, false);
    warnings.extend(notice);
    Section::new(
        if warnings.is_empty() {
            Status::Ok
        } else {
            Status::Warning
        },
        "Effective daemon configuration.",
        None,
        json!({
            "enabled": config.enabled,
            "idle_timeout_secs": config.idle_timeout_secs,
            "max_memory_mb": config.max_memory_mb.map_or_else(|| json!("automatic"), |value| json!(value)),
            "address": config.address,
            "log_level": filter.to_string(),
            "warnings": warnings,
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_store_report_marks_an_unconfirmed_jdk_path() {
        let cache = tempfile::tempdir().unwrap();
        let path = cache.path().join("index");
        let report = workspace_store(&path, true);
        assert_eq!(report.details["platform_default_unconfirmed"], true);
        assert_eq!(report.details["size_bytes"], 0);
        assert!(!path.exists());
        assert_eq!(
            workspace_store(&path, false).details["platform_default_unconfirmed"],
            false
        );
    }

    #[test]
    fn cli_report_finds_no_jdk_in_an_empty_search_environment() {
        use clap::Parser as _;

        let fixture = tempfile::tempdir().unwrap();
        let args = vlie::cli::Cli::try_parse_from([
            "vlie",
            "doctor",
            "--format",
            "json",
            "--project",
            fixture.path().to_str().unwrap(),
        ])
        .unwrap();
        let Some(vlie::cli::Commands::Doctor { project }) = args.command else {
            panic!("expected doctor subcommand");
        };
        let discovery = JdkDiscovery {
            analysis: |root| {
                vlie_stubs::JdkSearch {
                    java_home: Some(root.join("missing-home")),
                    unix_roots: &[root.join("empty-installations")],
                    path: Some(root.as_os_str().to_os_string()),
                    ..Default::default()
                }
                .inspect()
            },
            launcher: |root, _| {
                vlie_project::sync::inspect_launcher_jvm_in(root, None, Some(root.as_os_str()))
            },
        };
        let mut bytes = Vec::new();
        write_report(
            &project,
            args.config.as_deref(),
            args.format,
            &discovery,
            &mut bytes,
        )
        .unwrap();
        let report: Value = serde_json::from_slice(&bytes).unwrap();
        for section in ["analysis_jdk", "sync_jdk"] {
            assert_eq!(report[section]["status"], "error");
            assert!(report[section]["path"].is_null());
            assert!(
                report[section]["hint"]
                    .as_str()
                    .unwrap()
                    .contains("JAVA_HOME")
            );
        }
    }

    #[test]
    fn store_size_sums_nested_files_and_returns_none_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("absent");
        assert_eq!(store_size(&missing).unwrap(), None);

        let root = dir.path().join("store");
        let nested = root.join("sub/deep");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(root.join("a.bin"), b"12345").unwrap();
        std::fs::write(nested.join("b.bin"), b"6789").unwrap();
        assert_eq!(store_size(&root).unwrap(), Some(9));
    }

    #[test]
    fn model_section_reports_newer_schema_failed_builds_and_corrupt_json() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".vlie")).unwrap();
        std::fs::write(dir.path().join(".vlie/project.json"), "{not valid json").unwrap();
        let corrupt = model_section(&vlie_project::sync::inspect_model(dir.path()));
        assert_eq!(corrupt.status.label(), "error");
        assert_eq!(corrupt.details["freshness"], "invalid");
        assert!(corrupt.details["error"].is_string());

        let newer: ProjectConfig =
            serde_json::from_value(json!({ "version": 999, "modules": [] })).unwrap();
        let newer_section = model_section(&ModelInspection {
            path: dir.path().join(".vlie/project.json"),
            model: Ok(Some(newer)),
            writer_version: Some("9.9.9".into()),
            freshness: Some(Freshness::Current),
            last_sync_failure: None,
        });
        assert_eq!(newer_section.status.label(), "warning");
        assert_eq!(newer_section.summary, "Model uses a newer schema.");

        let failed: ProjectConfig = serde_json::from_value(json!({
            "version": vlie_project::sync::PROJECT_CONFIG_VERSION,
            "failed_builds": [{ "path": "sub", "error": "build failed" }],
            "modules": [],
        }))
        .unwrap();
        let failed_section = model_section(&ModelInspection {
            path: dir.path().join(".vlie/project.json"),
            model: Ok(Some(failed)),
            writer_version: None,
            freshness: Some(Freshness::Current),
            last_sync_failure: None,
        });
        assert_eq!(failed_section.status.label(), "warning");
        assert_eq!(
            failed_section.summary,
            "Model is current but a build reported a failure."
        );
    }

    #[test]
    fn build_tool_handles_bazel_and_unknown_workspaces() {
        let bazel = build_tool(LauncherInspection {
            system: BuildSystem::Bazel,
            launcher: Ok(Some(Launcher::System(std::path::PathBuf::from(
                "/usr/bin/bazel",
            )))),
        });
        assert_eq!(bazel.status.label(), "ok");
        assert_eq!(bazel.details["tool"], "bazel");
        assert_eq!(bazel.details["readiness"], "launchable");

        let unknown = build_tool(LauncherInspection {
            system: BuildSystem::Unknown,
            launcher: Ok(None),
        });
        assert_eq!(unknown.status.label(), "warning");
        assert_eq!(
            unknown.summary,
            "No Gradle, Maven, or Bazel workspace detected."
        );
        assert!(unknown.details["tool"].is_null());
    }

    #[test]
    fn network_skips_proxy_warning_for_bazel_and_unknown() {
        let dir = tempfile::tempdir().unwrap();
        let unknown = network(dir.path(), BuildSystem::Unknown);
        assert_eq!(unknown.status.label(), "ok");
        assert_eq!(unknown.summary, "No build tool downloads.");

        let bazel = network(dir.path(), BuildSystem::Bazel);
        assert_eq!(bazel.status.label(), "ok");
    }

    #[test]
    fn configuration_warns_when_daemon_section_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join(".vlie.toml");
        std::fs::write(&config_path, "[daemon]\nenabled = false\n").unwrap();
        let section = configuration(dir.path(), Some(&config_path));
        assert_eq!(section.status.label(), "warning");
        assert_eq!(
            section.summary,
            "[daemon] in workspace configuration is ignored."
        );
    }
}
