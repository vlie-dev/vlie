// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Authorize one attachment before starting its command, and translate its
//! CLI path arguments.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use clap::Parser as _;
use vlie::cli::{BenchScenario, Cli, Commands};
use vlie::daemon::{Call, Method};
use vlie_sync_dispatch::path_map::{PathMap, SESSION_PATHS_VAR, SessionPaths, require_under};

use super::listen::{Origin, RootPolicy};

/// The validated attachment, if the client or administrator supplied a path
/// policy.
///
/// # Errors
/// Rejects unavailable commands, invalid maps, or paths outside the grants.
pub fn attach(
    call: &Call,
    method: Method,
    origin: Origin,
    policy: &RootPolicy,
) -> io::Result<Option<SessionPaths>> {
    let token_roots = if origin == Origin::Address {
        policy.token.as_slice()
    } else {
        &[]
    };
    if call.path_map.is_empty() && policy.allow.is_empty() && token_roots.is_empty() {
        return Ok(None);
    }
    let map = PathMap::new(&call.path_map)?;
    let mut cli = Cli::try_parse_from(
        std::iter::once(OsString::from("vlie")).chain(call.args.iter().cloned()),
    )
    .map_err(io::Error::other)?;
    let project = match &cli.command {
        Some(Commands::Lsp {
            settings_schema: false,
        }) if method.is_lsp() => Path::new("."),
        Some(Commands::Check(check)) if method == Method::Command => &check.project,
        Some(Commands::Mcp { root }) if method == Method::Command => root,
        Some(Commands::Bench {
            scenario: BenchScenario::Query { project_dir, .. },
        }) if method == Method::Command => project_dir,
        Some(Commands::Run { workspace, .. } | Commands::Eval { workspace, .. })
            if method == Method::Command =>
        {
            &workspace.root
        }
        Some(Commands::Fmt { .. }) if method == Method::Command => Path::new("."),
        Some(Commands::Fix { project_dir, .. }) if method == Method::Command => project_dir,
        command => match command.as_ref().and_then(Commands::query_workspace) {
            Some(workspace) if method == Method::Command => &workspace.root,
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "command is unavailable in a confined attachment",
                ));
            }
        },
    };
    let allowed = if policy.allow.is_empty() {
        token_roots
    } else {
        &policy.allow
    };
    let session = SessionPaths::attach(
        map,
        PathBuf::from(&call.directory),
        project,
        allowed,
        &policy.libraries,
    )?;
    if !token_roots.is_empty() {
        require_under(session.root(), token_roots.iter().map(PathBuf::as_path))?;
    }
    translate_cli(&mut cli, &session)?;
    Ok(Some(session))
}

/// Translate the file a declaration target names, and keep it in the workspace.
fn translate_target(session: &SessionPaths, root: &Path, target: &mut String) -> io::Result<()> {
    if let Some((path, suffix)) = vlie_ide_navigation_targets::target::target_path(target) {
        let resolved = session.model_target(root, Path::new(path))?;
        session.check_workspace(&resolved)?;
        *target = format!("{}{suffix}", vlie_core::logical_path(&resolved));
    }
    Ok(())
}

/// Put the validated policy into the worker's own environment and working
/// directory.
///
/// # Errors
/// Returns an error if the policy cannot be serialized.
pub fn prepare_worker(call: &mut Call, session: &SessionPaths) -> io::Result<()> {
    call.directory = session.root().as_os_str().to_owned();
    call.environment
        .retain(|(name, _)| name != SESSION_PATHS_VAR);
    call.environment.push((
        SESSION_PATHS_VAR.into(),
        serde_json::to_string(session)
            .map_err(io::Error::other)?
            .into(),
    ));
    Ok(())
}

/// Translate the typed CLI arguments in the worker. The original client cwd
/// is part of the validated attachment, so relative arguments mean the same
/// thing on both sides.
///
/// # Errors
/// Rejects paths that cannot be translated or are outside the grants.
pub fn translate_cli(cli: &mut Cli, session: &SessionPaths) -> io::Result<()> {
    let read = |path: &mut PathBuf| -> io::Result<()> {
        *path = session.client_target(path)?;
        Ok(())
    };
    let workspace = |path: &mut PathBuf| -> io::Result<()> {
        read(path)?;
        session.check_workspace(path)
    };
    if let Some(config) = &mut cli.config {
        workspace(config)?;
    }
    match &mut cli.command {
        Some(Commands::Check(check)) => {
            let vlie::cli::CheckArgs {
                project,
                paths,
                changed_since,
                staged,
                file,
                output,
                no_sync,
                base,
                baseline,
                overlay,
                session_probe,
                ..
            } = check.as_mut();
            if base.is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "--base is unavailable in a confined attachment",
                ));
            }
            if changed_since.is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "--changed-since is unavailable in a confined attachment",
                ));
            }
            if *staged {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "--staged is unavailable in a confined attachment",
                ));
            }
            workspace(project)?;
            for path in paths {
                workspace(path)?;
            }
            for (path, file) in overlay {
                *path = session.model_target(project, path)?;
                if file.as_path() != Path::new("-") {
                    read(file)?;
                }
            }
            if let Some(file) = file {
                read(file)?;
            }
            if let Some(baseline) = baseline {
                read(baseline)?;
            }
            if let Some(output) = output {
                workspace(output)?;
            }
            // Build tools and internal probes can act outside the session's filesystem authority.
            *no_sync = true;
            if session_probe.is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "session probes are unavailable in a confined attachment",
                ));
            }
        }
        Some(Commands::Bench {
            scenario: BenchScenario::Query {
                project_dir, file, ..
            },
        }) => {
            workspace(project_dir)?;
            if let Some(file) = file {
                read(file)?;
            }
        }
        Some(Commands::Run {
            script,
            workspace: target,
            transform,
            ..
        }) => {
            if let Some(path) = &mut transform.diff {
                workspace(path)?;
            }
            if target.base.is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "--base is unavailable in a confined attachment",
                ));
            }
            workspace(&mut target.root)?;
            target.no_sync = true;
            if Path::new(script)
                .extension()
                .is_some_and(|extension| extension == "star")
            {
                let mut path = PathBuf::from(script.as_str());
                workspace(&mut path)?;
                *script = path.to_string_lossy().into_owned();
            }
        }
        Some(Commands::Eval {
            workspace: target, ..
        }) => {
            if target.base.is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "--base is unavailable in a confined attachment",
                ));
            }
            workspace(&mut target.root)?;
            target.no_sync = true;
        }
        Some(
            Commands::Def(query)
            | Commands::TypeDef(query)
            | Commands::Impls(query)
            | Commands::Refs(query)
            | Commands::Hierarchy { query, .. },
        ) => {
            workspace(&mut query.workspace.root)?;
            translate_target(session, &query.workspace.root, &mut query.target)?;
            query.workspace.no_sync = true;
        }
        Some(Commands::Hover(query) | Commands::TypeAt(query)) => {
            workspace(&mut query.workspace.root)?;
            translate_target(session, &query.workspace.root, &mut query.target)?;
            query.workspace.no_sync = true;
        }
        Some(Commands::Outline(query)) => {
            workspace(&mut query.workspace.root)?;
            query.path = session.model_target(&query.workspace.root, &query.path)?;
            session.check_workspace(&query.path)?;
            query.workspace.no_sync = true;
        }
        Some(Commands::Symbols(query)) => {
            workspace(&mut query.workspace.root)?;
            if let Some(directory) = &mut query.source_root {
                *directory = session.model_target(&query.workspace.root, directory)?;
                session.check_workspace(directory)?;
            }
            query.workspace.no_sync = true;
        }
        Some(Commands::Fmt {
            paths,
            stdin_filepath,
            changed_since,
            ..
        }) => {
            if changed_since.is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "--changed-since is unavailable in a confined attachment",
                ));
            }
            for path in paths {
                workspace(path)?;
            }
            if let Some(path) = stdin_filepath {
                workspace(path)?;
            }
        }
        Some(Commands::Fix {
            target,
            project_dir,
            no_sync,
            inject_stop,
            ..
        }) => {
            workspace(project_dir)?;
            *no_sync = true;
            if *inject_stop {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "--inject-stop is unavailable in a confined attachment",
                ));
            }
            if let Some(raw_target) = target {
                let (path_part, suffix) = vlie::cli::split_target_path(raw_target);
                let mut path = PathBuf::from(path_part);
                workspace(&mut path)?;
                *raw_target = format!("{}{suffix}", path.display());
            }
        }
        Some(Commands::Mcp { root }) => workspace(root)?,
        Some(Commands::Lsp {
            settings_schema: false,
        }) => {}
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "command is unavailable in a confined attachment",
            ));
        }
    }
    Ok(())
}
