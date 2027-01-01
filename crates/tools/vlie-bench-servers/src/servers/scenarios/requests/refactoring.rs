// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Group I: `prepareRename`, rename, the unresolved-import quickfix code action,
//! organize imports, extract and `codeAction/resolve`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::servers::Plan;
use crate::servers::catalog::{self, Spec};
use crate::servers::session::Session;
use vlie_bench_harness::facts::check;
use vlie_bench_harness::facts::positions::{Category, Expected, Location, Site};
use vlie_bench_harness::facts::schema::Pos;
use vlie_bench_harness::judge::{self, failed, satisfies};
use vlie_bench_harness::outcome::Outcome;

use super::text::{
    apply_edits, apply_workspace_edit, canonical, edits_for, lsp_range, offset, position,
};
use super::{
    Doc, at, file_text, not_offered, nothing_to_resolve, offered, offers_option, to_last_byte,
    unsent,
};

/// How long a quickfix code action waits for the error its edit causes.
const DIAGNOSTICS_WAIT: Duration = Duration::from_secs(30);

/// The import I4 plants, which no file uses.
const UNUSED_IMPORT: &str = "import java.util.zip.Adler32;";

/// The categories I1 and I2 ask at, each its own figure.
const RENAMED: [(Category, &str); 4] = [
    (Category::LocalIdentifier, "local"),
    (Category::PrivateMember, "private member"),
    (Category::PublicMember, "public member"),
    (Category::DeclarationName, "declaration name"),
];

pub(super) fn run(session: &mut Session<'_>, plan: &Plan) {
    prepare_rename(session, plan);
    rename(session, plan);
    let mut resolver = Resolver::new(session);
    code_action(session, plan, &mut resolver);
    organize_imports(session, plan, &mut resolver);
    extract(session, plan, &mut resolver);
    resolver.finish(session);
}

/// I1: `prepareRename` at a local, a private member, a public member and a
/// declaration's name, expecting the identifier's range; no site is a
/// method whose override family overrides a library method, which SPC-0360
/// refuses to rename.
fn prepare_rename(session: &mut Session<'_>, plan: &Plan) {
    let Some(spec) = offered(session, "I1") else {
        return;
    };
    if !offers_option(session, "renameProvider", "/prepareProvider") {
        not_offered(session, spec, spec.title);
        return;
    }
    for (category, kind) in RENAMED {
        let sites = session.facts.rename_positions(category, plan.positions);
        super::per_site(
            session,
            plan,
            spec,
            &format!("{}, {kind}", spec.title),
            &sites,
            "textDocument/prepareRename",
            |site, a| satisfies("textDocument/prepareRename", &site.expected, a),
        );
    }
}

/// I2: rename at the same sites, passing when the edit renames every range
/// SPC-0360 requires, a method's whole override family and a type's imports
/// and constructors beside the references javac resolved (REQ-3998), and
/// applies to a scratch copy of the files it touches, each then holding the
/// new name. The edit is never applied to the clone the server watches.
fn rename(session: &mut Session<'_>, plan: &Plan) {
    let Some(spec) = offered(session, "I2") else {
        return;
    };
    let scratch = std::env::temp_dir().join(format!("vlie-bench-rename-{}", std::process::id()));
    for (category, kind) in RENAMED {
        let sites = session.facts.rename_positions(category, plan.positions);
        let figure = format!("{}, {kind}", spec.title);
        for round in 0..plan.rounds {
            for site in &sites {
                let outcome = rename_at(session, spec, site, &scratch);
                session.record(spec, &figure, round, outcome);
            }
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
}

fn rename_at(
    session: &mut Session<'_>,
    spec: &Spec,
    site: &Site,
    scratch: &Path,
) -> (Outcome, Option<f64>) {
    let Expected::Target(target) = &site.expected else {
        return unsent();
    };
    let uri = match session.open(&site.file) {
        Ok(uri) => uri,
        Err(e) => return failed(&e),
    };
    let new_name = format!("{}Renamed", target.name);
    let mut params = at(&uri, site);
    params["newName"] = json!(new_name);
    let response = session.request("textDocument/rename", params);
    // The edit must rename every occurrence javac resolved to the symbol and
    // change nothing else, so a rename that misses a site or touches an
    // unrelated one fails without a compile of the clone. It is judged by
    // the text it leaves and not by how many edits make it: a server may
    // send one edit across two neighbouring occurrences.
    judge::judge(response, to_last_byte(spec), |a| {
        renames_exactly(a, &target.occurrences, &new_name, |p| {
            std::fs::read_to_string(p).ok()
        })
        .is_some_and(|applied| writes_scratch(&applied, scratch))
    })
}

/// Every file `edit` touches with its new text when applying it renames
/// exactly `occurrences` to `new_name`: each file that holds an occurrence
/// ends as if one edit replaced each identifier, a file without one is left
/// as it was, and none is missing. `None` otherwise.
fn renames_exactly(
    edit: &Value,
    occurrences: &[Location],
    new_name: &str,
    read: impl Fn(&Path) -> Option<String>,
) -> Option<Vec<(PathBuf, String)>> {
    let applied = apply_workspace_edit(edit, &read)?;
    let mut ideal: BTreeMap<PathBuf, Vec<Value>> = BTreeMap::new();
    for o in occurrences {
        let range = lsp_range(o.range.start(), o.range.end());
        ideal
            .entry(canonical(&o.file))
            .or_default()
            .push(json!({"range": range, "newText": new_name}));
    }
    // What is left in `ideal` at the end is a file the edit misses.
    for (path, text) in &applied {
        let edits = ideal.remove(&canonical(path)).unwrap_or_default();
        if apply_edits(&read(path)?, &edits)? != *text {
            return None;
        }
    }
    if !ideal.is_empty() {
        return None;
    }
    Some(applied)
}

/// Write each file of `applied` under `scratch`, so the edited text exists
/// outside the clone the server watches.
fn writes_scratch(applied: &[(PathBuf, String)], scratch: &Path) -> bool {
    if std::fs::create_dir_all(scratch).is_err() {
        return false;
    }
    applied.iter().enumerate().all(|(i, (path, text))| {
        let name = path
            .file_name()
            .map_or_else(|| "file".to_string(), |n| n.to_string_lossy().into_owned());
        std::fs::write(scratch.join(format!("{i}-{name}")), text).is_ok()
    })
}

/// The `codeAction/resolve` samples I6 takes from the actions I3, I4 and I5
/// receive without an edit, where the server resolves actions.
struct Resolver {
    spec: Option<&'static Spec>,
    recorded: bool,
}

impl Resolver {
    fn new(session: &mut Session<'_>) -> Resolver {
        let spec = catalog::find("I6");
        let resolves = session.offers("codeActionProvider")
            && offers_option(session, "codeActionProvider", "/resolveProvider");
        if let (Some(spec), false) = (spec, resolves) {
            not_offered(session, spec, spec.title);
            return Resolver {
                spec: None,
                recorded: true,
            };
        }
        Resolver {
            spec,
            recorded: false,
        }
    }

    /// Resolve `action`, recording I6, and return the resolved action.
    fn resolve(
        &mut self,
        session: &mut Session<'_>,
        round: usize,
        action: &Value,
    ) -> Option<Value> {
        let spec = self.spec?;
        let response = session.request("codeAction/resolve", action.clone());
        let resolved = response.as_ref().ok().and_then(|r| r.result.clone().ok());
        let outcome = judge::judge(response, false, |a| action_edit(a).is_some());
        session.record(spec, spec.title, round, outcome);
        self.recorded = true;
        resolved
    }

    /// Record that no action came without its edit, so I6 had nothing to
    /// resolve, when no sample was taken.
    fn finish(self, session: &mut Session<'_>) {
        if let (Some(spec), false) = (self.spec, self.recorded) {
            nothing_to_resolve(session, spec, "no action came without its edit");
        }
    }
}

/// The `WorkspaceEdit` an action carries: its `edit`, or one passed as an
/// argument of its command, as some servers apply it.
fn action_edit(action: &Value) -> Option<&Value> {
    if let Some(edit) = action.get("edit") {
        return Some(edit);
    }
    let arguments = match action.get("command") {
        Some(Value::Object(command)) => command.get("arguments"),
        _ => action.get("arguments"),
    };
    arguments
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|a| a.get("changes").is_some() || a.get("documentChanges").is_some())
}

/// Whether `action` is a `CodeAction` whose edit the server defers to
/// `codeAction/resolve`.
fn is_deferred(action: &Value) -> bool {
    action.get("title").is_some()
        && !action.get("command").is_some_and(Value::is_string)
        && action_edit(action).is_none()
}

/// The actions of a code-action answer.
fn actions(answer: &Value) -> Vec<Value> {
    answer.as_array().cloned().unwrap_or_default()
}

/// Whether `action`'s edit to `file` inserts text holding `needle`.
fn inserts(action: &Value, file: &Path, needle: &str) -> bool {
    action_edit(action).is_some_and(|edit| {
        edits_for(edit, file).iter().any(|e| {
            e.get("newText")
                .and_then(Value::as_str)
                .is_some_and(|t| t.contains(needle))
        })
    })
}

/// The `CodeActionParams` for `range` in `uri`.
fn action_params(uri: &str, range: Value, diagnostics: Vec<Value>, only: Option<&str>) -> Value {
    let mut context = json!({});
    context["diagnostics"] = Value::Array(diagnostics);
    context["triggerKind"] = json!(1);
    if let Some(only) = only {
        context["only"] = json!([only]);
    }
    let mut params = json!({"textDocument": {"uri": uri}});
    params["range"] = range;
    params["context"] = context;
    params
}

/// I3: an import removed through `didChange`, the error on the type's first
/// use awaited, and code actions asked for its range; passes when any
/// action's edit adds the import back, directly or once resolved.
fn code_action(session: &mut Session<'_>, plan: &Plan, resolver: &mut Resolver) {
    let Some(spec) = offered(session, "I3") else {
        return;
    };
    let sites = session
        .facts
        .positions(Category::ImportedType, plan.positions);
    for round in 0..plan.rounds {
        for site in &sites {
            let outcome = diagnostic_code_action_at(session, round, site, resolver);
            session.record(spec, spec.title, round, outcome);
        }
    }
}

fn diagnostic_code_action_at(
    session: &mut Session<'_>,
    round: usize,
    site: &Site,
    resolver: &mut Resolver,
) -> (Outcome, Option<f64>) {
    let Expected::Target(target) = &site.expected else {
        return unsent();
    };
    let (Some(first), Some(class)) = (target.occurrences.first(), &target.class_name) else {
        return unsent();
    };
    let import = format!("import {}", class.replace('$', "."));
    let mut doc = match Doc::open(session, &site.file) {
        Ok(doc) => doc,
        Err(e) => return failed(&e),
    };
    let Some(removed) = blank_line(&doc.text, site.position.line()) else {
        return (Outcome::NoSite, None);
    };
    let outcome = match doc.replace(session, removed) {
        Err(e) => failed(&e),
        Ok(edited) => {
            match wait_error(session, &doc.uri, first.range.0, edited, DIAGNOSTICS_WAIT) {
                Err(outcome) => (outcome, None),
                Ok(diagnostic) => {
                    let range = diagnostic["range"].clone();
                    let params = action_params(&doc.uri, range, vec![diagnostic], None);
                    let response = session.request("textDocument/codeAction", params);
                    let file = doc.path.clone();
                    judge::judge(response, false, |a| {
                        adds_back(a, &file, &import, &target.name, |action| {
                            resolver.resolve(session, round, action)
                        })
                    })
                }
            }
        }
    };
    doc.restore(session);
    outcome
}

/// Whether one of `answer`'s actions inserts `import`, or a deferred action
/// naming `simple` in its title does once `resolve`d (REQ-4002).
fn adds_back(
    answer: &Value,
    file: &Path,
    import: &str,
    simple: &str,
    mut resolve: impl FnMut(&Value) -> Option<Value>,
) -> bool {
    let actions = actions(answer);
    if actions.iter().any(|a| inserts(a, file, import)) {
        return true;
    }
    actions
        .iter()
        .filter(|a| is_deferred(a) && a["title"].as_str().is_some_and(|t| t.contains(simple)))
        .any(|a| resolve(a).is_some_and(|a| inserts(&a, file, import)))
}

/// Whether the code action options `options` name an extract refactoring,
/// `refactor.extract` or the whole `refactor` kind, the answer I5 asks for
/// (REQ-4004).
fn offers_extract(options: &Value) -> bool {
    options["codeActionKinds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .any(|kind| kind == "refactor" || kind.split('.').take(2).eq(["refactor", "extract"]))
}

/// `text` with line `line`'s content removed and its line break kept, so
/// every other line stays where it was.
fn blank_line(text: &str, line: u32) -> Option<String> {
    let start = offset(text, Pos(line, 0))?;
    let end = start + text[start..].find('\n').unwrap_or(text.len() - start);
    Some(format!("{}{}", &text[..start], &text[end..]))
}

/// The first error on `line` of `uri` reported after `since` and within
/// `limit` from now: pulled where the server offers it, else pushed.
fn wait_error(
    session: &mut Session<'_>,
    uri: &str,
    line: u32,
    since: Instant,
    limit: Duration,
) -> Result<Value, Outcome> {
    let deadline = Instant::now() + limit;
    if session.offers("diagnosticProvider") {
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let response = session
                .client
                .request(
                    "textDocument/diagnostic",
                    json!({"textDocument": {"uri": uri}}),
                    left,
                )
                .map_err(|e| judge::failure(&e))?;
            if let Some(found) = response.result.ok().and_then(|a| error_on(&a, line)) {
                return Ok(found);
            }
            if Instant::now() > deadline {
                return Err(Outcome::Timeout);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let message = session
            .client
            .wait_notification(left, |m| {
                m["method"] == "textDocument/publishDiagnostics" && m["params"]["uri"] == uri
            })
            .map_err(|e| judge::failure(&e))?;
        if message.first < since {
            continue;
        }
        if let Some(found) = error_on(&message.value["params"], line) {
            return Ok(found);
        }
    }
}

/// The first error (severity 1) of a diagnostics answer whose range covers
/// `line`.
fn error_on(answer: &Value, line: u32) -> Option<Value> {
    let list = answer
        .get("items")
        .or_else(|| answer.get("diagnostics"))
        .unwrap_or(answer);
    list.as_array()?
        .iter()
        .find(|d| check::error_on_line(&json!([d]), line))
        .cloned()
}

/// I4: `source.organizeImports` on a file with an unused import planted
/// through `didChange`; passes when the action's edit, applied to the text,
/// removes it.
fn organize_imports(session: &mut Session<'_>, plan: &Plan, resolver: &mut Resolver) {
    let Some(spec) = offered(session, "I4") else {
        return;
    };
    let mut files: Vec<PathBuf> = session
        .facts
        .positions(Category::ImportedType, usize::MAX)
        .into_iter()
        .map(|s| s.file)
        .collect();
    files.dedup();
    let files = super::evenly(&files, plan.positions);
    for round in 0..plan.rounds {
        for file in &files {
            let outcome = organize_at(session, round, file, resolver);
            session.record(spec, spec.title, round, outcome);
        }
    }
}

fn organize_at(
    session: &mut Session<'_>,
    round: usize,
    file: &Path,
    resolver: &mut Resolver,
) -> (Outcome, Option<f64>) {
    let mut doc = match Doc::open(session, file) {
        Ok(doc) => doc,
        Err(e) => return failed(&e),
    };
    let Some(line) = doc.text.lines().position(|l| l.starts_with("import ")) else {
        return (Outcome::NoSite, None);
    };
    let Some(start) = offset(&doc.text, Pos(line as u32, 0)) else {
        return (Outcome::NoSite, None);
    };
    let planted = format!(
        "{}{UNUSED_IMPORT}\n{}",
        &doc.text[..start],
        &doc.text[start..]
    );
    let outcome = match doc.replace(session, planted) {
        Err(e) => failed(&e),
        Ok(_) => {
            let line = line as u32;
            let range = lsp_range(Pos(line, 0), Pos(line, UNUSED_IMPORT.len() as u32));
            let params = action_params(&doc.uri, range, Vec::new(), Some("source.organizeImports"));
            let response = session.request("textDocument/codeAction", params);
            let (path, text) = (doc.path.clone(), doc.text.clone());
            judge::judge(response, false, |a| {
                actions(a).iter().any(|action| {
                    let action = if is_deferred(action) {
                        match resolver.resolve(session, round, action) {
                            Some(resolved) => resolved,
                            None => return false,
                        }
                    } else {
                        action.clone()
                    };
                    removes_planted(&action, &path, &text)
                })
            })
        }
    };
    doc.restore(session);
    outcome
}

/// Whether `action`'s edit to `file`, applied to `text`, takes the planted
/// import out.
fn removes_planted(action: &Value, file: &Path, text: &str) -> bool {
    action_edit(action)
        .map(|edit| edits_for(edit, file))
        .and_then(|edits| apply_edits(text, &edits))
        .is_some_and(|after| !after.contains(UNUSED_IMPORT))
}

/// I5: `refactor.extract` actions for an unqualified call expression;
/// passes on any extract action. A server whose code actions name neither
/// `refactor.extract` nor `refactor` is recorded not offered (REQ-4004).
fn extract(session: &mut Session<'_>, plan: &Plan, resolver: &mut Resolver) {
    let Some(spec) = offered(session, "I5") else {
        return;
    };
    if !offers_extract(&session.provider_options("codeActionProvider")) {
        not_offered(session, spec, spec.title);
        return;
    }
    let calls: Vec<(Site, Value)> = session
        .facts
        .positions(Category::CallSite, usize::MAX)
        .into_iter()
        .filter_map(|s| {
            let range = call_range(&file_text(&s)?, s.position)?;
            Some((s, range))
        })
        .collect();
    let calls = super::evenly(&calls, plan.positions);
    for round in 0..plan.rounds {
        for (site, range) in &calls {
            let outcome = match session.open(&site.file) {
                Err(e) => failed(&e),
                Ok(uri) => {
                    let params =
                        action_params(&uri, range.clone(), Vec::new(), Some("refactor.extract"));
                    let response = session.request("textDocument/codeAction", params);
                    judge::judge(response, false, |a| {
                        let extracts: Vec<Value> = actions(a)
                            .into_iter()
                            .filter(|x| {
                                x["kind"]
                                    .as_str()
                                    .is_some_and(|k| k.starts_with("refactor.extract"))
                            })
                            .collect();
                        if let Some(deferred) = extracts.iter().find(|x| is_deferred(x)) {
                            resolver.resolve(session, round, deferred);
                        }
                        !extracts.is_empty()
                    })
                }
            };
            session.record(spec, spec.title, round, outcome);
        }
    }
}

/// The range of the unqualified call whose name starts at `at`, from the
/// name to its closing parenthesis, or `None` for a qualified call, which
/// isn't an expression from its name.
fn call_range(text: &str, at: Pos) -> Option<Value> {
    let start = offset(text, at)?;
    if text[..start].trim_end().ends_with(['.', ':']) {
        return None;
    }
    let rest = &text[start..];
    let open = rest.find('(')?;
    if !rest[..open]
        .chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
    {
        return None;
    }
    let mut depth = 0;
    for (i, c) in rest[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth == 1 => {
                let end = start + open + i + 1;
                return Some(lsp_range(at, position(text, end)));
            }
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::servers::session::tests::Fixture;

    /// An error pulled after the limit is late, however long one request may
    /// take.
    #[test]
    fn an_error_answered_after_the_limit_is_a_timeout() {
        let fixture = Fixture::new(&[], &[]);
        let error = json!({"severity": 1, "range": lsp_range(Pos(0, 0), Pos(0, 1))});
        let mut session = fixture.session(json!({"diagnosticProvider": {}}), move |_| {
            std::thread::sleep(Duration::from_millis(400));
            Some(Ok(json!({"items": [error]})))
        });
        let limit = Duration::from_millis(50);
        let waited = wait_error(&mut session, "file:///p/A.java", 0, Instant::now(), limit);
        assert_eq!(waited, Err(Outcome::Timeout));
    }

    /// REQ-3944: no action came without its edit because the server crashed,
    /// so there is no telling what it offers.
    #[test]
    fn a_dead_server_s_action_resolve_is_a_crash() {
        let fixture = Fixture::new(&[], &[]);
        let offered = json!({"codeActionProvider": {"resolveProvider": true}});
        let mut session = fixture.dead_session(offered);
        run(&mut session, &Plan::default());
        assert_eq!(session.outcomes("I6"), [Outcome::Crashed]);
    }

    /// JDT LS answers a rename of two neighbouring occurrences with one edit
    /// across both; the text it leaves is the rename's, so it passes.
    #[test]
    fn a_rename_passes_by_the_text_it_leaves_whatever_its_edits() {
        let text = "int t = 1;\nt = 2;\nint u = 3;\n";
        let occurrences = [
            Location {
                file: PathBuf::from("/p/A.java"),
                range: vlie_bench_harness::facts::schema::Span(0, 4, 0, 5),
            },
            Location {
                file: PathBuf::from("/p/A.java"),
                range: vlie_bench_harness::facts::schema::Span(1, 0, 1, 1),
            },
        ];
        let read = |_: &Path| Some(text.to_string());
        let one = |range: Value, new_text: &str| {
            json!({"documentChanges": [{"textDocument": {"uri": "file:///p/A.java", "version": null},
                "edits": [{"range": range, "newText": new_text}]}]})
        };
        let merged = one(lsp_range(Pos(0, 4), Pos(1, 1)), "tRenamed = 1;\ntRenamed");
        assert!(renames_exactly(&merged, &occurrences, "tRenamed", read).is_some());
        let missed = one(lsp_range(Pos(0, 4), Pos(0, 5)), "tRenamed");
        assert!(renames_exactly(&missed, &occurrences, "tRenamed", read).is_none());
        let wider = one(
            lsp_range(Pos(0, 4), Pos(2, 5)),
            "tRenamed = 1;\ntRenamed = 2;\nint u",
        );
        assert!(renames_exactly(&wider, &occurrences, "tRenamed", read).is_some());
        let unrelated = one(
            lsp_range(Pos(0, 4), Pos(2, 5)),
            "tRenamed = 1;\ntRenamed = 2;\nint uRenamed",
        );
        assert!(renames_exactly(&unrelated, &occurrences, "tRenamed", read).is_none());
    }

    /// REQ-4002: a server may offer several types of one simple name in any
    /// order, so the fix passes when any deferred candidate, once resolved,
    /// inserts the expected import.
    #[test]
    fn the_import_fix_passes_when_any_candidate_inserts_the_import() {
        let file = Path::new("/p/A.java");
        let candidate = |n: u32, package: &str| json!({"title": format!("Import 'Node' ({package})"), "data": {"id": n}});
        let answer = json!([
            candidate(1, "javax.swing.tree"),
            candidate(2, "org.w3c.dom")
        ]);
        let resolve = |action: &Value| {
            let title = action["title"].as_str()?;
            let package = title.split(['(', ')']).nth(1)?;
            let edit = json!({"changes": {"file:///p/A.java": [{"range":
                lsp_range(Pos(1, 0), Pos(1, 0)), "newText": format!("import {package}.Node;\n")}]}});
            Some(json!({"title": title, "edit": edit}))
        };
        assert!(adds_back(
            &answer,
            file,
            "import org.w3c.dom.Node",
            "Node",
            resolve
        ));
        assert!(!adds_back(
            &answer,
            file,
            "import java.util.Node",
            "Node",
            resolve
        ));
    }

    /// REQ-4004: I5 asks for an extraction only of a server whose code
    /// actions name the extract kind or the whole refactor kind.
    #[test]
    fn extract_is_offered_only_under_an_extract_or_refactor_kind() {
        let kinds = |k: Value| json!({"codeActionKinds": k, "resolveProvider": true});
        assert!(offers_extract(&kinds(json!([
            "quickfix",
            "refactor.extract"
        ]))));
        assert!(offers_extract(&kinds(json!(["refactor"]))));
        assert!(offers_extract(&kinds(json!(["refactor.extract.variable"]))));
        assert!(!offers_extract(&kinds(json!([
            "quickfix",
            "source.organizeImports",
            "refactor.inline"
        ]))));
        assert!(!offers_extract(&json!({})));
    }

    #[test]
    fn a_blank_line_keeps_every_other_line_in_place() {
        let text = "package a;\nimport b.C;\nclass A {}\n";
        assert_eq!(
            blank_line(text, 1).as_deref(),
            Some("package a;\n\nclass A {}\n")
        );
    }

    #[test]
    fn a_call_range_spans_an_unqualified_call_only() {
        let text = "    int x = size(of(a), b) + 1;\n    y = list.size();\n";
        assert_eq!(
            call_range(text, Pos(0, 12)),
            Some(lsp_range(Pos(0, 12), Pos(0, 26)))
        );
        assert_eq!(call_range(text, Pos(1, 13)), None);
    }

    #[test]
    fn an_action_edit_is_found_in_the_action_or_its_command() {
        let edit = json!({"changes": {"file:///p/A.java": [{"range": lsp_range(Pos(0, 0), Pos(0, 0)),
            "newText": "import b.C;\n"}]}});
        let literal = json!({"title": "Import C", "edit": edit});
        let command = json!({"title": "Import C", "command": "java.apply.workspaceEdit",
            "arguments": [edit]});
        let deferred = json!({"title": "Import C", "data": {"id": 1}});
        let file = Path::new("/p/A.java");
        assert!(inserts(&literal, file, "import b.C"));
        assert!(inserts(&command, file, "import b.C"));
        assert!(!is_deferred(&literal));
        assert!(!is_deferred(&command));
        assert!(is_deferred(&deferred));
        let removing = json!({"edit": {"changes": {"file:///p/A.java": [{"range":
            lsp_range(Pos(1, 0), Pos(2, 0)), "newText": ""}]}}});
        let text = format!("package a;\n{UNUSED_IMPORT}\nclass A {{}}\n");
        assert!(removes_planted(&removing, file, &text));
        assert!(!removes_planted(&literal, file, &text));
    }
}
