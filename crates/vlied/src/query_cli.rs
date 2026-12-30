// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! CLI rendering for symbol, location and type queries.

use std::fmt::Write as _;
use std::path::Path;

use vlie::cli::{Commands, OutputFormat, QueryWorkspace};
use vlied::navigation::{Query, Request, Row};

use crate::project_cli::{
    SyncReporting, ensure_model_current, report_failure, report_sync_failure, resolve_dir,
};
use crate::streams::{emit, report};

/// What a query command runs under.
pub(crate) struct Context<'a> {
    pub config: Option<&'a Path>,
    pub quiet: bool,
    pub format: OutputFormat,
    pub stderr_terminal: bool,
    pub workspace: Option<(&'a mut vlied::WorkspaceSession, &'a Path)>,
    pub daemon_process: Option<u32>,
}

/// Run a command that queries symbols, locations or types.
pub(crate) fn dispatch(command: Commands, context: Context<'_>) -> i32 {
    use vlie::cli::NavigationOperation as Nav;

    let navigate = |operation, args: vlie::cli::NavigationArgs, context| {
        let query = Query::Navigate {
            operation,
            target: args.target,
        };
        run(query, args.limit, args.workspace, context)
    };
    match command {
        Commands::Def(args) => navigate(Nav::Definition, args, context),
        Commands::TypeDef(args) => navigate(Nav::TypeDefinition, args, context),
        Commands::Impls(args) => navigate(Nav::Implementations, args, context),
        Commands::Refs(args) => navigate(Nav::References, args, context),
        Commands::Hierarchy {
            query,
            call,
            incoming,
            ..
        } => {
            let operation = match (call, incoming) {
                (true, true) => Nav::IncomingCalls,
                (true, false) => Nav::OutgoingCalls,
                (false, true) => Nav::Subtypes,
                (false, false) => Nav::Supertypes,
            };
            navigate(operation, query, context)
        }
        Commands::Symbols(args) => {
            let query = Query::Symbols {
                query: args.query,
                scope: args.scope,
                source_root: args.source_root,
                kind: args.kind,
            };
            run(query, args.limit, args.workspace, context)
        }
        Commands::Outline(args) => {
            let query = Query::Outline { path: args.path };
            run(query, args.limit, args.workspace, context)
        }
        Commands::Hover(args) => {
            let query = Query::Hover {
                target: args.target,
            };
            run(query, None, args.workspace, context)
        }
        Commands::TypeAt(args) => {
            let query = Query::TypeAt {
                target: args.target,
            };
            run(query, None, args.workspace, context)
        }
        _ => crate::invocation::refuse(),
    }
}

fn run(query: Query, limit: Option<usize>, target: QueryWorkspace, context: Context<'_>) -> i32 {
    let Context {
        config,
        quiet,
        format,
        stderr_terminal,
        workspace,
        daemon_process,
    } = context;
    let mut standalone = vlied::WorkspaceSession::default();
    let (session, root, config) = match workspace {
        Some((session, directory)) => (
            session,
            directory.join(target.root),
            config.map(|path| directory.join(path)),
        ),
        None => (
            &mut standalone,
            resolve_dir(target.root),
            config.map(Path::to_path_buf),
        ),
    };
    if !root.is_dir() {
        return report_failure(format_args!(
            "workspace directory {} is not a directory",
            root.display()
        ));
    }
    if let Err(error) = ensure_model_current(
        &root,
        target.no_sync,
        SyncReporting::for_cli(quiet, format, stderr_terminal),
        None,
    ) {
        return report_sync_failure(&error);
    }
    // What the error names, which the query consumes.
    let subject = match &query {
        Query::Navigate { target, .. } | Query::Hover { target } | Query::TypeAt { target } => {
            target.clone()
        }
        Query::Outline { path } => path.display().to_string(),
        Query::Symbols { query, .. } => query.clone(),
    };
    let request = Request {
        query,
        limit: vlied::output::limit::result_limit(limit, format),
    };
    let mut answer = match session.inspect(&root, config.as_deref(), &request, &mut |warning| {
        report(format_args!("warning: {warning}"));
    }) {
        Ok(answer) => answer,
        Err(error) => return report_failure(crate::project_cli::format_error_chain(&error)),
    };
    match vlied::worker_text_sources(daemon_process, &root) {
        Ok(sources) => answer
            .disk_sources
            .extend(sources.into_iter().map(|(path, _)| path)),
        Err(error) => {
            return report_failure(format_args!(
                "could not obtain editor buffer provenance: {error}"
            ));
        }
    }
    answer.disk_sources.sort();
    answer.disk_sources.dedup();
    for path in &answer.disk_sources {
        report(format_args!("{}: text_source=disk", path.display()));
    }
    let mut rendered = String::new();
    for row in &answer.rows {
        let line = match format {
            OutputFormat::Json | OutputFormat::Agent => match serde_json::to_string(row) {
                Ok(line) => line,
                Err(error) => return report_failure(error),
            },
            _ => text(row),
        };
        let _ = writeln!(rendered, "{line}");
    }
    if !rendered.is_empty()
        && let Err(code) = emit(format_args!("{rendered}"))
    {
        return code;
    }
    let omitted = answer.omitted;
    if omitted.results > 0 {
        report(format_args!(
            "{}",
            omitted_notice(omitted.results, omitted.files)
        ));
    }
    if let Some(error) = answer.error {
        report(format_args!("vlie: {error}: {subject}"));
    }
    answer.code
}

fn omitted_notice(results: usize, files: usize) -> String {
    format!(
        "vlie: {results} more result{} in {files} file{} not shown; pass --limit 0 or narrow the target",
        if results == 1 { "" } else { "s" },
        if files == 1 { "" } else { "s" }
    )
}

fn text(row: &Row) -> String {
    match row {
        Row::Location(found) => format!(
            "{}:{}:{} {}",
            found.path, found.line, found.column, found.target
        ),
        Row::Declaration(found) => format!(
            "{}{}:{}:{} {} {}",
            "  ".repeat(found.depth.unwrap_or_default()),
            found.path,
            found.line,
            found.column,
            found.kind,
            found.target.as_deref().unwrap_or("-")
        ),
        Row::Hover { text, .. } => text.clone(),
        Row::Type { ty } => ty.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlied::navigation::{Declaration, Location};

    #[test]
    fn text_formats_rows_including_indented_and_untargeted_declarations() {
        let loc = Row::Location(Location {
            path: "src/A.java".into(),
            line: 3,
            column: 7,
            target: "pkg.A".into(),
        });
        assert_eq!(text(&loc), "src/A.java:3:7 pkg.A");

        let untargeted = Row::Declaration(Declaration {
            path: "src/A.java".into(),
            line: 10,
            column: 5,
            kind: "method",
            name: "run".into(),
            target: None,
            depth: Some(2),
        });
        assert_eq!(text(&untargeted), "    src/A.java:10:5 method -");

        let targeted = Row::Declaration(Declaration {
            path: "src/A.java".into(),
            line: 1,
            column: 1,
            kind: "class",
            name: "A".into(),
            target: Some("pkg.A".into()),
            depth: None,
        });
        assert_eq!(text(&targeted), "src/A.java:1:1 class pkg.A");

        assert_eq!(
            text(&Row::Hover {
                markdown: "`int`".into(),
                text: "int".into(),
            }),
            "int"
        );
        assert_eq!(
            text(&Row::Type {
                ty: "String".into()
            }),
            "String"
        );
    }

    #[test]
    fn omitted_notice_uses_singular_and_plural_nouns() {
        assert_eq!(
            omitted_notice(1, 1),
            "vlie: 1 more result in 1 file not shown; pass --limit 0 or narrow the target"
        );
        assert_eq!(
            omitted_notice(3, 1),
            "vlie: 3 more results in 1 file not shown; pass --limit 0 or narrow the target"
        );
        assert_eq!(
            omitted_notice(5, 2),
            "vlie: 5 more results in 2 files not shown; pass --limit 0 or narrow the target"
        );
    }

    #[test]
    fn run_rejects_non_directory_root_with_exit_2() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("does-not-exist");
        let code = run(
            Query::Hover {
                target: "Foo".into(),
            },
            None,
            QueryWorkspace {
                root: missing,
                no_sync: true,
            },
            Context {
                config: None,
                quiet: true,
                format: OutputFormat::Text,
                stderr_terminal: false,
                workspace: None,
                daemon_process: None,
            },
        );
        assert_eq!(code, 2);
    }
}
