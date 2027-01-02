// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The changes of one `setup`, `update` or `uninstall`: computed from what is
//! on disk, printed, and written only to files that still hold what was
//! printed.

use std::fmt::Write as _;
use std::path::Path;
use std::path::PathBuf;

use super::Action;
use super::Host;
use super::Parts;
use super::Request;
use super::SkillsDir;
use super::entry::Entry;
use super::entry::read_optional;
use super::format_error_chain;
use super::skills_dirs;
use crate::agents::AgentAdapter;
use crate::atomic_output::AtomicFileOps;
use crate::daemon_target::EntryDaemon;
use crate::patch;
use crate::patch::PatchError;
use crate::record::Records;
use crate::skills;
use crate::skills::FileDiff;
use crate::skills::SkillsError;
use crate::skills::UninstallReport;
use crate::skills::UpdateReport;

/// The `.bak` file beside a configuration file, and what happens to it.
pub(super) enum Backup {
    Keep,
    Create(PathBuf),
    /// Delete the backup, which holds this text.
    Delete(PathBuf, String),
}

/// What a config change tells the record.
pub(super) enum Note {
    Wrote { had_entry: bool },
    Removed,
}

pub(super) enum Step {
    Config {
        agent: &'static str,
        label: &'static str,
        executable: bool,
        file: FileDiff,
        backup: Backup,
        note: Note,
    },
    Update {
        dir: SkillsDir,
        force: bool,
        /// The agents `setup` records as users of the skills.
        owners: Vec<&'static str>,
        report: UpdateReport,
    },
    Uninstall {
        dir: SkillsDir,
        release: bool,
        report: UninstallReport,
    },
}

fn verb(file: &FileDiff) -> &'static str {
    match (&file.before, &file.after) {
        (None, _) => "create",
        (_, None) => "delete",
        _ => "change",
    }
}

fn render(file: &FileDiff) -> String {
    let path = file.path.display();
    let diff = patch::unified_diff(
        &path.to_string(),
        file.before.as_deref().unwrap_or_default(),
        file.after.as_deref().unwrap_or_default(),
    );
    format!("{} {path}\n{diff}", verb(file))
}

impl Step {
    /// Every file the step creates, changes or deletes, as (verb, path).
    fn files(&self) -> Vec<(&'static str, PathBuf)> {
        match self {
            Self::Config { file, backup, .. } => {
                let mut files = vec![(verb(file), file.path.clone())];
                match backup {
                    Backup::Keep => {}
                    Backup::Create(path) => files.push(("create", path.clone())),
                    Backup::Delete(path, _) => files.push(("delete", path.clone())),
                }
                files
            }
            Self::Update { dir, report, .. } => skills_files(&report.changes, lock_creation(dir)),
            Self::Uninstall { dir, report, .. } => {
                skills_files(&report.changes, lock_creation(dir))
            }
        }
    }

    pub(super) fn warnings(&self) -> Vec<String> {
        match self {
            Self::Config { .. } => Vec::new(),
            Self::Update { dir, report, .. } => warnings(&dir.path, &report.warnings),
            Self::Uninstall { dir, report, .. } => warnings(&dir.path, &report.warnings),
        }
    }

    pub(super) fn preview(&self) -> String {
        match self {
            Self::Config {
                agent,
                label,
                file,
                backup,
                ..
            } => {
                let mut text = format!("{agent}: {label}\n{}", render(file));
                match backup {
                    Backup::Keep => {}
                    Backup::Create(path) => {
                        let _ = writeln!(
                            text,
                            "create {}, a copy of {} as it is now",
                            path.display(),
                            file.path.display()
                        );
                    }
                    Backup::Delete(path, _) => {
                        let _ = writeln!(text, "delete {}", path.display());
                    }
                }
                text
            }
            Self::Update { dir, report, .. } => {
                skills_preview(dir, &report.changes, lock_creation(dir))
            }
            Self::Uninstall { dir, report, .. } => {
                skills_preview(dir, &report.changes, lock_creation(dir))
            }
        }
    }

    /// Writes the previewed change and returns what it has to warn about.
    pub(super) fn apply(
        &self,
        records: &mut Ledger,
        publication: &dyn AtomicFileOps,
    ) -> Result<Vec<String>, String> {
        match self {
            Self::Config {
                file,
                backup,
                note,
                executable,
                ..
            } => {
                let creates = matches!(backup, Backup::Create(_));
                let created = patch::commit_with_permissions(
                    &file.path,
                    file.before.as_deref(),
                    file.after.as_deref(),
                    creates,
                    *executable,
                    publication,
                )
                .map_err(|error| patch_error(&file.path, &error))?;
                if let Backup::Delete(path, text) = backup {
                    patch::commit_with(path, Some(text), None, false, publication)
                        .map_err(|error| patch_error(path, &error))?;
                }
                let mut next = records.saved.clone();
                match (note, &file.after) {
                    (Note::Wrote { had_entry }, Some(after)) => next.wrote(
                        &file.path,
                        file.before.as_deref(),
                        after,
                        *had_entry,
                        created.is_some(),
                    ),
                    _ => next.forget(&file.path),
                }
                records.save(next, publication)?;
                let kept = creates && created.is_none();
                Ok(kept
                    .then(|| {
                        format!(
                            "{}: a backup appeared since the preview and was kept",
                            file.path.display()
                        )
                    })
                    .into_iter()
                    .collect())
            }
            Self::Update {
                dir,
                force,
                owners,
                report,
            } => {
                let store = skills::DirectoryStore::with_operations(&dir.path, publication);
                skills::SkillInstallation::new(&store)
                    .apply_update(&skills::embedded_bundle(), *force, owners, report)
                    .map(|_| Vec::new())
                    .map_err(|error| skills_error(&dir.path, &error))
            }
            Self::Uninstall {
                dir,
                release,
                report,
            } => {
                let owners = release.then_some(dir.agents.as_slice());
                let store = skills::DirectoryStore::with_operations(&dir.path, publication);
                skills::SkillInstallation::new(&store)
                    .apply_uninstall(owners, report)
                    .map(|_| Vec::new())
                    .map_err(|error| skills_error(&dir.path, &error))
            }
        }
    }
}

const CHANGED: &str = "changed since the preview, so it was left as it is; run the command again";

fn patch_error(path: &Path, error: &PatchError) -> String {
    match error {
        PatchError::Conflict { .. } => format!("{}: {CHANGED}", path.display()),
        _ => format!("{}: {}", path.display(), format_error_chain(error)),
    }
}

fn skills_error(dir: &Path, error: &SkillsError) -> String {
    match error {
        SkillsError::Conflict { path } => format!("{}: {CHANGED}", path.display()),
        _ => format!("{}: {}", dir.display(), format_error_chain(error)),
    }
}

/// What a write creates when the directory has no lock file yet.
fn lock_creation(dir: &SkillsDir) -> Option<(&'static str, PathBuf)> {
    let path = dir.path.join(skills::LOCK_FILE_NAME);
    (!path.exists()).then_some(("create", path))
}

fn skills_files(
    changes: &[FileDiff],
    lock: Option<(&'static str, PathBuf)>,
) -> Vec<(&'static str, PathBuf)> {
    changes
        .iter()
        .map(|file| (verb(file), file.path.clone()))
        .chain(lock)
        .collect()
}

fn skills_preview(
    dir: &SkillsDir,
    changes: &[FileDiff],
    lock: Option<(&'static str, PathBuf)>,
) -> String {
    let mut text = format!(
        "{}: skills in {}\n",
        dir.agents.join(", "),
        dir.path.display()
    );
    for file in changes {
        text.push_str(&render(file));
    }
    if let Some((verb, path)) = lock {
        let _ = writeln!(text, "{verb} {}", path.display());
    }
    text
}

fn warnings(dir: &Path, warnings: &[skills::SkillWarning]) -> Vec<String> {
    warnings
        .iter()
        .map(|warning| format!("{}: {warning}", dir.display()))
        .collect()
}

/// The record file as the run last read or wrote it.
pub(super) struct Ledger {
    path: Option<PathBuf>,
    text: Option<String>,
    saved: Records,
}

impl Ledger {
    fn load(host: &Host) -> Result<Self, String> {
        let loaded = Records::load_with_text(&host.env)?;
        Ok(Self {
            path: loaded.path,
            text: loaded.text,
            saved: loaded.records,
        })
    }

    fn save(&mut self, next: Records, publication: &dyn AtomicFileOps) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if next == self.saved {
            return Ok(());
        }
        let text = next.render();
        patch::commit_with(
            path,
            self.text.as_deref(),
            text.as_deref(),
            false,
            publication,
        )
        .map_err(|error| patch_error(path, &error))?;
        self.text = text;
        self.saved = next;
        Ok(())
    }

    /// The record file's change once every step is applied.
    fn change(&self, steps: &[Step]) -> Option<FileDiff> {
        let path = self.path.clone()?;
        let mut next = self.saved.clone();
        for step in steps {
            if let Step::Config {
                file, backup, note, ..
            } = step
            {
                match (note, &file.after) {
                    (Note::Wrote { had_entry }, Some(after)) => next.wrote(
                        &file.path,
                        file.before.as_deref(),
                        after,
                        *had_entry,
                        matches!(backup, Backup::Create(_)),
                    ),
                    _ => next.forget(&file.path),
                }
            }
        }
        (next != self.saved).then(|| FileDiff {
            path,
            before: self.text.clone(),
            after: next.render(),
        })
    }

    pub(super) fn preview(&self, steps: &[Step]) -> String {
        self.change(steps).map_or_else(String::new, |file| {
            format!("vlie: record of its changes\n{}", render(&file))
        })
    }

    /// How many files the steps create, change and delete.
    pub(super) fn summary(&self, steps: &[Step]) -> String {
        let mut verbs: Vec<&str> = steps
            .iter()
            .flat_map(Step::files)
            .map(|(verb, _)| verb)
            .collect();
        verbs.extend(self.change(steps).as_ref().map(verb));
        let count = |wanted: &str| verbs.iter().filter(|verb| **verb == wanted).count();
        format!(
            "Summary: {} to create, {} to change, {} to delete.",
            count("create"),
            count("change"),
            count("delete")
        )
    }
}

/// The steps of a request, what there is to say about them and what couldn't
/// be read.
pub(super) struct Plan {
    pub steps: Vec<Step>,
    pub records: Ledger,
    pub notes: Vec<String>,
    pub warn_raw_token: bool,
    pub errors: Vec<String>,
}

/// Fails, with nothing planned, when the record can't be read.
pub(super) fn plan(host: &Host, request: &Request) -> Result<Plan, String> {
    let mut plan = Plan {
        steps: Vec::new(),
        records: Ledger::load(host)?,
        notes: Vec::new(),
        warn_raw_token: false,
        errors: Vec::new(),
    };
    let parts = match request.action {
        Action::Setup(parts) => parts,
        Action::Update { .. } | Action::Uninstall => Parts {
            mcp: true,
            skills: true,
            hooks: true,
        },
    };
    if parts.mcp {
        for agent in &request.agents {
            if let Err(error) = plan_entry(host, request, agent, &mut plan) {
                plan.errors.push(error);
            }
        }
    }
    if parts.hooks {
        for agent in &request.agents {
            if let Err(error) = plan_hook(host, request, agent, &mut plan) {
                plan.errors.push(error);
            }
        }
    }
    if parts.skills {
        for dir in skills_dirs(host, &request.agents, request.scope) {
            let path = dir.path.clone();
            if let Err(error) = plan_skills(request, dir, &mut plan) {
                plan.errors.push(skills_error(&path, &error));
            }
        }
    }
    Ok(plan)
}

fn plan_entry(
    host: &Host,
    request: &Request,
    agent: &'static AgentAdapter,
    plan: &mut Plan,
) -> Result<(), String> {
    let Some(entry) = Entry::read(host, agent, request.scope) else {
        if matches!(request.action, Action::Setup(_)) {
            plan.notes.push(format!(
                "{}: no project-scope MCP configuration; use --scope user for its entry",
                agent.id
            ));
        }
        return Ok(());
    };
    let entry = entry?;
    let path = entry.path.display().to_string();
    let document = entry.document.as_deref().unwrap_or_default();
    let patched = match (request.action, &entry.current) {
        (Action::Setup(_), _) | (Action::Update { .. }, Some(_)) => {
            let desired = entry.desired(host);
            if host.daemon.raw_token_present
                && matches!(
                    entry.daemon_target_for(host, &desired),
                    EntryDaemon::Addressed {
                        token_file: None,
                        ..
                    }
                )
            {
                plan.warn_raw_token = true;
            }
            agent.patch_mcp_value(request.scope, document, &desired)
        }
        (Action::Uninstall, Some(_)) => agent.unpatch_mcp_doc(request.scope, document),
        (Action::Update { .. } | Action::Uninstall, None) => return Ok(()),
    }
    .map_err(|error| format!("{path}: {}", format_error_chain(&error)))?;
    if !patched.changed {
        return Ok(());
    }
    let has_raw_token = entry.has_raw_token();
    plan_config_edit(
        request,
        plan,
        ConfigEdit {
            agent: agent.id,
            label: "MCP entry",
            executable: false,
            path: entry.path,
            document: entry.document,
            patched: patched.content,
            had_entry: entry.current.is_some(),
            has_raw_token,
        },
    )
}

struct ConfigEdit {
    agent: &'static str,
    label: &'static str,
    executable: bool,
    path: PathBuf,
    document: Option<String>,
    patched: String,
    had_entry: bool,
    has_raw_token: bool,
}

fn plan_config_edit(request: &Request, plan: &mut Plan, edit: ConfigEdit) -> Result<(), String> {
    let backup_path = patch::backup_target(&edit.path)
        .map_err(|error| format!("{}: {}", edit.path.display(), format_error_chain(&error)))?;
    let backup_text = read_optional(&backup_path)?;
    let (after, note, back_up, drop_backup) = if matches!(request.action, Action::Uninstall) {
        let removal = plan.records.saved.removal(
            &edit.path,
            edit.document.as_deref().unwrap_or_default(),
            edit.patched,
            backup_text.as_deref(),
        );
        (
            removal.after,
            Note::Removed,
            removal.back_up && !edit.has_raw_token,
            removal.drop_backup,
        )
    } else {
        (
            Some(edit.patched),
            Note::Wrote {
                had_entry: edit.had_entry,
            },
            !edit.has_raw_token,
            false,
        )
    };
    if edit.has_raw_token && backup_text.is_none() && edit.document.is_some() {
        plan.notes.push(format!(
            "{}: skipped backup because the existing entry contains {}",
            edit.path.display(),
            vlie_ipc::TOKEN_VAR
        ));
    }
    let backup = match backup_text {
        Some(text) if drop_backup => Backup::Delete(backup_path, text),
        None if back_up && edit.document.is_some() => Backup::Create(backup_path),
        _ => Backup::Keep,
    };
    plan.steps.push(Step::Config {
        agent: edit.agent,
        label: edit.label,
        executable: edit.executable,
        file: FileDiff {
            path: edit.path,
            before: edit.document,
            after,
        },
        backup,
        note,
    });
    Ok(())
}

fn plan_skills(request: &Request, dir: SkillsDir, plan: &mut Plan) -> Result<(), SkillsError> {
    let installed = skills::read_manifest(&dir.path)?.is_some();
    match request.action {
        Action::Setup(_) => {
            let owners = dir.agents.clone();
            plan_update(dir, false, owners, plan)
        }
        Action::Update { force } if installed => plan_update(dir, force, Vec::new(), plan),
        Action::Uninstall if installed => {
            let owners = request.named.then_some(dir.agents.as_slice());
            let report = skills::preview_uninstall(&dir.path, owners)?;
            if !report.owners_left.is_empty() {
                plan.notes.push(format!(
                    "{}: skills stay, set up for {} too",
                    dir.path.display(),
                    report.owners_left.join(", ")
                ));
            }
            if !report.changes.is_empty() {
                plan.steps.push(Step::Uninstall {
                    dir,
                    release: request.named,
                    report,
                });
            }
            Ok(())
        }
        Action::Update { .. } | Action::Uninstall => Ok(()),
    }
}

fn plan_update(
    dir: SkillsDir,
    force: bool,
    owners: Vec<&'static str>,
    plan: &mut Plan,
) -> Result<(), SkillsError> {
    let report = skills::preview_update(&dir.path, force, &owners)?;
    for warning in warnings(&dir.path, &report.warnings)
        .into_iter()
        .filter(|_| report.changes.is_empty())
    {
        plan.notes.push(format!("warning: {warning}"));
    }
    if !report.changes.is_empty() {
        plan.steps.push(Step::Update {
            dir,
            force,
            owners,
            report,
        });
    }
    Ok(())
}

fn plan_hook(
    host: &Host,
    request: &Request,
    agent: &'static AgentAdapter,
    plan: &mut Plan,
) -> Result<(), String> {
    let install = !matches!(request.action, Action::Uninstall);
    let update = matches!(request.action, Action::Update { .. });
    let Some(hook) = super::hooks::Hook::read(host, agent, request.scope)? else {
        if install && !update {
            plan.notes.push(format!(
                "{}: post-edit hooks are unavailable in this scope",
                agent.id
            ));
        }
        return Ok(());
    };
    let owned = plan.records.saved.contains(&hook.path);
    let installed = hook.installed(&plan.records.saved);
    let refresh = installed
        && owned
        && plan
            .records
            .saved
            .matches(&hook.path, hook.document.as_deref());
    if install && hook.current() {
        return Ok(());
    }
    if install && !installed && owned {
        plan.notes.push(format!(
            "{}: keeping modified or missing hook",
            hook.path.display()
        ));
        return Ok(());
    }
    if update && !installed {
        return Ok(());
    }
    if install && installed && !refresh {
        plan.notes
            .push(format!("{}: keeping customized hook", hook.path.display()));
        return Ok(());
    }
    if !install && (!installed || !owned) {
        if owned || installed {
            plan.notes.push(format!(
                "{}: keeping hook with unverified ownership",
                hook.path.display()
            ));
        }
        return Ok(());
    }
    let changed = hook.changed(install, refresh)?;
    plan_config_edit(
        request,
        plan,
        ConfigEdit {
            agent: agent.id,
            label: "post-edit hook",
            executable: hook.executable,
            path: hook.path,
            document: hook.document,
            patched: changed,
            had_entry: installed,
            has_raw_token: false,
        },
    )
}
