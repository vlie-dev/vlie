// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Group Q: files changed on disk outside the editor, timed until the
//! server's answers match the disk (REQ-3966). Every scenario puts the
//! scratch clone back as it found it, so later sessions see it unchanged.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{ONCE, at_position, poll_until};
use crate::servers::catalog;
use vlie_bench_harness::judge;
use vlie_bench_harness::outcome::Outcome;
use crate::servers::record::ScenarioResult;
use crate::servers::session::{
    REQUEST_TIMEOUT, Session, client_capabilities, file_uri, seconds,
};
use vlie_bench_harness::facts::positions::{Category, Expected, Location, Site};
use vlie_bench_harness::facts::{Facts, check};
use vlie_bench_harness::lsp_client::Message;
use vlie_bench_harness::servers::{Description, LaunchContext};

/// `FileChangeType`: created, changed and deleted.
const CREATED: u8 = 1;
const CHANGED: u8 = 2;
const DELETED: u8 = 3;

/// The files Q4 changes at once.
const MASS: usize = 200;

/// How long Q5 waits for a server to find a file nobody told it about. A
/// server with no watcher never does, so waiting out the 60 s a request may
/// take would idle most of a run on an answer that isn't coming.
const UNNOTIFIED_LIMIT: Duration = Duration::from_secs(15);

/// How long Q5 waits for its session's server to find a type the project
/// already declares, before it writes the new one.
const READY_LIMIT: Duration = Duration::from_secs(10 * 60);

/// How long Q5 waits for a server that hasn't advertised workspace symbol
/// to register it.
const REGISTRATION_WAIT: Duration = Duration::from_secs(5);

/// Q5's figure.
const UNNOTIFIED_FIGURE: &str = "written file to symbol, no notification";

pub(super) fn run(session: &mut Session<'_>) {
    if offered(session, "Q1", "workspaceSymbolProvider") {
        created(session, "Q1", true);
    }
    if offered(session, "Q2", "referencesProvider") {
        deleted(session);
    }
    renamed(session);
    if offered(session, "Q4", "workspaceSymbolProvider") {
        mass_change(session);
    }
}

/// Whether the server offers `capability`, which scenario `id` reads its
/// figure from; `not offered` is recorded when it doesn't (REQ-3945).
fn offered(session: &mut Session<'_>, id: &str, capability: &str) -> bool {
    let offered = session.offers(capability);
    if let (Some(spec), false) = (catalog::find(id), offered) {
        session.record(spec, spec.title, ONCE, (Outcome::NotOffered, None));
    }
    offered
}

/// Q5: a session of its own, started after the main one has finished on the
/// same clone, whose client declares no watched-file registration
/// (REQ-3996). Once the server finds a type the project declares, a new
/// class is written beside it with no notification and timed until
/// workspace symbol finds it. Returns Q5's results, or the outcome that kept
/// the session from starting.
pub(crate) fn unwatched_discovery(
    desc: &Description,
    ctx: &LaunchContext,
    facts: &Facts,
    log: &Path,
) -> Result<Vec<ScenarioResult>, Outcome> {
    let Some(spec) = catalog::find("Q5") else {
        return Ok(Vec::new());
    };
    let capabilities = client_capabilities(false).map_err(|e| judge::failure(&e))?;
    let log = log.with_extension("q5.log");
    let mut session = Session::start_with(desc, ctx, facts, (&log, "warm"), &capabilities)
        .map_err(|e| judge::failure(&e))?;
    match discoverable(&mut session) {
        Ok(()) => created(&mut session, "Q5", false),
        Err(outcome) => session.record(spec, UNNOTIFIED_FIGURE, ONCE, (outcome, None)),
    }
    Ok(session
        .finish()
        .into_iter()
        .filter(|r| r.id == "Q5")
        .collect())
}

/// Wait until the server offers workspace symbol and has read the project,
/// or return the outcome Q5 has instead of a time.
fn discoverable(session: &mut Session<'_>) -> Result<(), Outcome> {
    if !session.offers_within("workspaceSymbolProvider", REGISTRATION_WAIT)? {
        return Err(Outcome::NotOffered);
    }
    ready(session)
}

/// Wait until workspace symbol finds the public type of the first file Q5
/// writes beside, so the server has read the project before Q5's clock
/// starts.
fn ready(session: &mut Session<'_>) -> Result<(), Outcome> {
    let Some(anchor) = closed_sources(session, 1).into_iter().next() else {
        return Ok(());
    };
    let Some(stem) = anchor
        .file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
    else {
        return Ok(());
    };
    let declared = matches!(&anchor.expected, Expected::Symbols(names) if names.contains(&stem));
    if !declared {
        return Ok(());
    }
    symbol_found(session, Instant::now(), READY_LIMIT, &stem).map(|_| ())
}

type Sample = (Outcome, Option<f64>);

fn record(session: &mut Session<'_>, id: &str, figure: &str, sample: Sample) {
    if let Some(spec) = catalog::find(id) {
        session.record(spec, figure, ONCE, sample);
    }
}

/// Tell the server about `changes`, each a path and its change type.
fn notify_watched(session: &mut Session<'_>, changes: &[(&Path, u8)]) -> anyhow::Result<Instant> {
    let changes: Vec<Value> = changes
        .iter()
        .map(|(path, kind)| json!({"uri": file_uri(path), "type": kind}))
        .collect();
    session.client.notify(
        "workspace/didChangeWatchedFiles",
        json!({"changes": changes}),
    )
}

/// What Q5 records without writing a file, given the server's `messages`:
/// `not offered` when the server registered a watcher although the client
/// declared no watched-file registration, because a client that took the
/// watcher would owe it the file events Q5 withholds (REQ-3996).
fn unwatched_precondition(messages: &[Message]) -> Option<Outcome> {
    registered_watcher(messages).then_some(Outcome::NotOffered)
}

/// Whether `messages` register `workspace/didChangeWatchedFiles`.
fn registered_watcher(messages: &[Message]) -> bool {
    messages.iter().any(|m| {
        m.value["method"] == "client/registerCapability"
            && m.value["params"]["registrations"]
                .as_array()
                .is_some_and(|r| {
                    r.iter()
                        .any(|r| r["method"] == "workspace/didChangeWatchedFiles")
                })
    })
}

/// The `package` declaration of Java `text`, as a line, or nothing.
fn package_line(text: &str) -> String {
    text.lines()
        .find_map(|l| l.trim().strip_prefix("package "))
        .map(|p| format!("package {};\n", p.trim_end_matches(';').trim()))
        .unwrap_or_default()
}

/// Whether Q may change `path` on disk: it lies in the scratch clone, so
/// the corpus is never touched, and no document is open for it, so the
/// editor's text doesn't hide the disk's.
fn writable(session: &Session<'_>, path: &Path) -> bool {
    path.starts_with(&session.project) && session.client.version(&file_uri(path)).is_none()
}

/// Up to `count` source files of the project Q may change. The position rule
/// spreads its picks over the whole project, and earlier groups hold some of
/// those files open, so it is asked for more than `count` and the open ones
/// are dropped; asked for one, it names the first file, which is the first
/// file every session opens.
fn closed_sources(session: &Session<'_>, count: usize) -> Vec<Site> {
    session
        .facts
        .positions(Category::SourceFile, count * 2 + 64)
        .into_iter()
        .filter(|s| writable(session, &s.file))
        .take(count)
        .collect()
}

/// A workspace-symbol query whose answer passes when it names `name`.
fn symbol_found(
    session: &mut Session<'_>,
    since: Instant,
    limit: Duration,
    name: &str,
) -> Result<Instant, Outcome> {
    let query = json!({"query": name});
    let names = [name.to_string()];
    poll_until(session, since, limit, "workspace/symbol", &query, |a| {
        check::symbols_contain(a, &names).passed
    })
}

/// Q1 and Q5: a new class written beside an existing source file, timed
/// until workspace symbol finds it, from the notification (Q1) or, with
/// none sent, from the write (Q5). Q5's figure names whether the server
/// registered a watcher of its own.
fn created(session: &mut Session<'_>, id: &str, notify: bool) {
    let figure = if notify {
        "created file to symbol"
    } else {
        UNNOTIFIED_FIGURE
    };
    let Some(anchor) = closed_sources(session, 1).into_iter().next() else {
        return record(session, id, figure, (Outcome::NoSite, None));
    };
    let name = format!("VlieBenchCreated{id}");
    let path = anchor.file.with_file_name(format!("{name}.java"));
    let package = std::fs::read_to_string(&anchor.file)
        .map(|t| package_line(&t))
        .unwrap_or_default();
    if !notify && let Some(outcome) = unwatched_precondition(session.client.notifications()) {
        return record(session, id, figure, (outcome, None));
    }
    if let Err(e) = std::fs::write(&path, format!("{package}public class {name} {{\n}}\n")) {
        return record(session, id, figure, judge::failed(&e.into()));
    }
    let written = Instant::now();
    let since = if notify {
        notify_watched(session, &[(&path, CREATED)])
    } else {
        Ok(written)
    };
    let limit = if notify {
        REQUEST_TIMEOUT
    } else {
        UNNOTIFIED_LIMIT
    };
    let sample = match since {
        Ok(since) => match symbol_found(session, since, limit, &name) {
            Ok(at) => (Outcome::Passed, Some(seconds(at, since))),
            Err(outcome) => (outcome, None),
        },
        Err(e) => judge::failed(&e),
    };
    record(session, id, figure, sample);
    let _ = std::fs::remove_file(&path);
    let _ = notify_watched(session, &[(&path, DELETED)]);
}

/// Whether two paths name one file, comparing canonical parents so a
/// deleted file still compares.
fn same_path(a: &Path, b: &Path) -> bool {
    let canonical = |p: &Path| {
        let parent = p.parent().and_then(|d| d.canonicalize().ok());
        (parent, p.file_name().map(ToOwned::to_owned))
    };
    canonical(a) == canonical(b)
}

/// The files of a location answer.
fn answer_files(answer: &Value) -> Vec<PathBuf> {
    answer
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|l| l.get("uri").or_else(|| l.get("targetUri")))
        .filter_map(Value::as_str)
        .filter_map(check::uri_path)
        .collect()
}

/// A declaration whose references reach a file no document is open for,
/// other than its own: the site, that file and the occurrences elsewhere.
fn deletion_target(session: &Session<'_>) -> Option<(Site, PathBuf, Vec<Location>)> {
    for site in session
        .facts
        .positions(Category::DeclarationName, usize::MAX)
    {
        let Expected::Target(target) = &site.expected else {
            continue;
        };
        let Some(declared) = &target.location else {
            continue;
        };
        let doomed = target
            .occurrences
            .iter()
            .map(|o| &o.file)
            .find(|f| **f != declared.file && writable(session, f));
        let Some(doomed) = doomed else {
            continue;
        };
        let rest: Vec<Location> = target
            .occurrences
            .iter()
            .filter(|o| o.file != *doomed && *o != declared)
            .cloned()
            .collect();
        if !rest.is_empty() {
            return Some((site.clone(), doomed.clone(), rest));
        }
    }
    None
}

/// Q2: a file that references a declaration deleted from disk, timed from
/// the notification until references on the declaration no longer name it
/// and still name the references elsewhere.
fn deleted(session: &mut Session<'_>) {
    const FIGURE: &str = "deleted file to references";
    let Some((site, doomed, rest)) = deletion_target(session) else {
        return;
    };
    let uri = match session.open(&site.file) {
        Ok(uri) => uri,
        Err(e) => return record(session, "Q2", FIGURE, judge::failed(&e)),
    };
    let Ok(text) = std::fs::read_to_string(&doomed) else {
        return;
    };
    if std::fs::remove_file(&doomed).is_err() {
        return;
    }
    let mut params = at_position(&uri, site.position);
    params["context"] = json!({"includeDeclaration": true});
    let sample = match notify_watched(session, &[(&doomed, DELETED)]) {
        Ok(since) => {
            let gone = poll_until(
                session,
                since,
                REQUEST_TIMEOUT,
                "textDocument/references",
                &params,
                |a| {
                    !answer_files(a).iter().any(|f| same_path(f, &doomed))
                        && check::locations_contain(a, &rest).passed
                },
            );
            match gone {
                Ok(at) => (Outcome::Passed, Some(seconds(at, since))),
                Err(outcome) => (outcome, None),
            }
        }
        Err(e) => judge::failed(&e),
    };
    record(session, "Q2", FIGURE, sample);
    let _ = std::fs::write(&doomed, text);
    let _ = notify_watched(session, &[(&doomed, CREATED)]);
}

/// Whether the server takes the file operation `operation`, such as
/// `willRename`, in `initialize` or by a later registration of `method`.
fn offers_file_operation(session: &mut Session<'_>, operation: &str, method: &str) -> bool {
    let advertised = session.capabilities["workspace"]["fileOperations"]
        .get(operation)
        .is_some_and(|v| !v.is_null());
    advertised
        || session.client.notifications().iter().any(|m| {
            m.value["method"] == "client/registerCapability"
                && m.value["params"]["registrations"]
                    .as_array()
                    .is_some_and(|r| r.iter().any(|r| r["method"] == method))
        })
}

/// A top-level type's file no document is open for, and the files that
/// import it by a single-type import.
fn rename_target(session: &Session<'_>) -> Option<(PathBuf, Vec<PathBuf>)> {
    let sources: Vec<PathBuf> = session
        .facts
        .positions(Category::SourceFile, usize::MAX)
        .into_iter()
        .map(|s| s.file)
        .collect();
    let imports = session.facts.positions(Category::ImportedType, usize::MAX);
    let imported: BTreeSet<String> = imports
        .iter()
        .filter_map(|s| match &s.expected {
            Expected::Target(t) => t.class_name.clone(),
            _ => None,
        })
        .collect();
    for class in imported {
        let suffix = format!("{}.java", class.replace('.', "/"));
        let Some(file) = sources.iter().find(|f| f.ends_with(&suffix)) else {
            continue;
        };
        if !writable(session, file) {
            continue;
        }
        let importers: BTreeSet<PathBuf> = imports
            .iter()
            .filter(|s| {
                matches!(&s.expected, Expected::Target(t) if t.class_name.as_deref() == Some(&class))
            })
            .map(|s| s.file.clone())
            .filter(|f| f != file)
            .collect();
        if !importers.is_empty() {
            return Some((file.clone(), importers.into_iter().collect()));
        }
    }
    None
}

/// The files a `WorkspaceEdit` changes.
fn edited_files(answer: &Value) -> Vec<PathBuf> {
    let mut uris: Vec<&str> = answer
        .get("changes")
        .and_then(Value::as_object)
        .map(|c| c.keys().map(String::as_str).collect())
        .unwrap_or_default();
    for change in answer
        .get("documentChanges")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(uri) = change.pointer("/textDocument/uri").and_then(Value::as_str) {
            uris.push(uri);
        }
    }
    uris.into_iter().filter_map(check::uri_path).collect()
}

/// Q3: `willRenameFiles` for a type's file, passing when the edit it
/// returns changes every file that imports the type; then the rename on
/// disk and `didRenameFiles`, both undone after. The edit isn't applied.
fn renamed(session: &mut Session<'_>) {
    const FIGURE: &str = "willRenameFiles to edit";
    let Some(spec) = catalog::find("Q3") else {
        return;
    };
    if !offers_file_operation(session, "willRename", "workspace/willRenameFiles") {
        session.record(spec, FIGURE, ONCE, (Outcome::NotOffered, None));
        return;
    }
    let Some((file, importers)) = rename_target(session) else {
        return;
    };
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let moved = file.with_file_name(format!("{stem}VlieBench.java"));
    let rename = |from: &Path, to: &Path| json!({"files": [{"oldUri": file_uri(from), "newUri": file_uri(to)}]});
    let answer = session.client.request(
        "workspace/willRenameFiles",
        rename(&file, &moved),
        REQUEST_TIMEOUT,
    );
    let sample = judge::judge(answer, false, |a| {
        let edited = edited_files(a);
        importers
            .iter()
            .all(|i| edited.iter().any(|e| same_path(e, i)))
    });
    session.record(spec, FIGURE, ONCE, sample);
    let did_rename = offers_file_operation(session, "didRename", "workspace/didRenameFiles");
    let forward = rename(&file, &moved);
    if std::fs::rename(&file, &moved).is_ok() {
        if did_rename {
            let _ = session.client.notify("workspace/didRenameFiles", forward);
        }
        let _ = std::fs::rename(&moved, &file);
        if did_rename {
            let _ = session
                .client
                .notify("workspace/didRenameFiles", rename(&moved, &file));
        }
    }
}

/// The class Q4 appends to its `i`th file.
fn mass_class(i: usize) -> String {
    format!("VlieBenchMass{i}")
}

/// Q4: a second top-level class appended to each of [`MASS`] files, one
/// notification for them all, timed until workspace symbol finds the last
/// file's class; every file is then written back and the server told.
fn mass_change(session: &mut Session<'_>) {
    const FIGURE: &str = "200 changed files to symbol";
    let files = closed_sources(session, MASS * 2);
    let files: Vec<(PathBuf, String)> = files
        .into_iter()
        .filter_map(|s| Some((s.file.clone(), std::fs::read_to_string(&s.file).ok()?)))
        .take(MASS)
        .collect();
    if files.len() < MASS {
        return;
    }
    let mut written = Vec::new();
    for (i, (path, text)) in files.iter().enumerate() {
        let appended = format!("{text}\nclass {} {{\n}}\n", mass_class(i));
        if std::fs::write(path, appended).is_ok() {
            written.push(path.as_path());
        }
    }
    let changes: Vec<(&Path, u8)> = written.iter().map(|p| (*p, CHANGED)).collect();
    let sample = match notify_watched(session, &changes) {
        Ok(since) => match symbol_found(session, since, REQUEST_TIMEOUT, &mass_class(MASS - 1)) {
            Ok(at) => (Outcome::Passed, Some(seconds(at, since))),
            Err(outcome) => (outcome, None),
        },
        Err(e) => judge::failed(&e),
    };
    record(session, "Q4", FIGURE, sample);
    for (path, text) in &files {
        let _ = std::fs::write(path, text);
    }
    let _ = notify_watched(session, &changes);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::servers::session::registration;
    use crate::servers::session::tests::Fixture;

    /// REQ-3996: a server that registers a watcher although the client
    /// declared no watched-file registration waits for events Q5 withholds,
    /// so Q5 records `not offered` rather than a timeout; one that
    /// registers none is measured.
    #[test]
    fn a_watcher_registered_against_the_client_is_not_measured() {
        let watcher = [registration(
            "workspace/didChangeWatchedFiles",
            json!({"watchers": [{"globPattern": "**/*.java"}]}),
        )];
        assert_eq!(unwatched_precondition(&watcher), Some(Outcome::NotOffered));
        let other = [registration("textDocument/completion", json!({}))];
        assert_eq!(unwatched_precondition(&other), None);
        assert_eq!(unwatched_precondition(&[]), None);
    }

    /// REQ-3945: nothing is sent to a server that doesn't offer the request
    /// a figure is read from.
    #[test]
    fn a_file_change_nobody_can_ask_about_is_not_offered() {
        let source = ("A.java", "class A {}\n");
        let fixture = Fixture::new(&[source], &[]);
        let mut session = fixture.session(json!({}), |_| None);
        run(&mut session);
        for id in ["Q1", "Q2", "Q3", "Q4"] {
            assert_eq!(session.outcomes(id), [Outcome::NotOffered], "{id}");
        }
    }

    /// REQ-3944: a server that exits before it registers workspace symbol
    /// didn't decline to offer it.
    #[test]
    fn a_crash_before_a_registration_is_q5_s_outcome() {
        let fixture = Fixture::new(&[], &[]);
        let mut dead = fixture.dead_session(json!({}));
        assert_eq!(discoverable(&mut dead), Err(Outcome::Crashed));
        let mut broken = fixture.broken_session();
        assert_eq!(discoverable(&mut broken), Err(Outcome::Error));
    }

    /// REQ-4012: Q5 runs in a session of its own, where nothing else gives
    /// it a row when the project has no file to write beside.
    #[test]
    fn a_project_without_a_closed_source_gives_q5_no_site() {
        let fixture = Fixture::new(&[], &[]);
        let offered = json!({"workspaceSymbolProvider": true});
        let mut session = fixture.session(offered, |_| Some(Ok(json!([]))));
        created(&mut session, "Q5", false);
        assert_eq!(session.outcomes("Q5"), [Outcome::NoSite]);
    }

    #[test]
    fn a_package_line_is_taken_from_the_first_package_declaration() {
        assert_eq!(
            package_line("// x\npackage a.b ;\nclass A {}"),
            "package a.b;\n"
        );
        assert_eq!(package_line("class A {}"), "");
    }

    #[test]
    fn a_workspace_edit_names_its_files_in_either_form() {
        let changes = json!({"changes": {"file:///a/B.java": []}});
        assert_eq!(edited_files(&changes), vec![PathBuf::from("/a/B.java")]);
        let documents = json!({"documentChanges": [
            {"textDocument": {"uri": "file:///a/C.java", "version": 1}, "edits": []},
            {"kind": "rename", "oldUri": "file:///a/D.java", "newUri": "file:///a/E.java"}
        ]});
        assert_eq!(edited_files(&documents), vec![PathBuf::from("/a/C.java")]);
    }

    #[test]
    fn a_deleted_file_still_compares_by_its_parent() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("Gone.java");
        let spelled = dir.path().join(".").join("Gone.java");
        assert!(same_path(&gone, &spelled));
        assert!(!same_path(&gone, &dir.path().join("Other.java")));
    }
}
