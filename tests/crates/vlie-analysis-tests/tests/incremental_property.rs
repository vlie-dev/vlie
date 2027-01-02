// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Incremental analysis must agree with a fresh database on the same texts.
//!
//! A case is a workspace of Java and Kotlin files and a sequence of steps.
//! Each step changes the warmed database as a VFS change does, and then every
//! file is observed and compared with a database built from scratch. The
//! observable holds intermediate queries too (see [`observe::observe`]),
//! because a change to a type's superclass can leave the diagnostics
//! unchanged while a stale memo still names the old superclass.

#[path = "incremental_property/generated.rs"]
mod generated;
#[path = "incremental_property/generics.rs"]
mod generics;
#[path = "incremental_property/observe.rs"]
mod observe;
#[path = "incremental_property/render.rs"]
mod render;
#[path = "incremental_property/single_file.rs"]
mod single_file;
#[path = "incremental_property/workspace.rs"]
mod workspace;

use vlie_test_support as _;

use std::collections::BTreeMap;
use std::sync::Arc;

use vlie_core::{FileId, Language};
use vlie_diagnostics::Diagnostic;
use vlie_salsa::{AvailabilityLevel, Durability, TestDb, VfsChange};

/// One change to the workspace.
#[derive(Debug, Clone, Copy)]
enum Step<'a> {
    /// Replace the text of the file at a path.
    Edit(&'a str, &'a str),
    /// Add a file. A path deleted earlier gets its `FileId` and its place in
    /// the workspace back, as the VFS gives it.
    Create(&'a str, &'a str),
    /// Remove the file at a path.
    Delete(&'a str),
}

/// What the analysis of one file answers.
#[derive(Debug, PartialEq, Eq)]
struct Observed {
    /// The file's text, which the diagnostics' ranges index.
    text: String,
    /// The complete diagnostics, their related locations and other context
    /// included. Both databases number the files alike, so these compare as
    /// values.
    diagnostics: Arc<[Diagnostic]>,
    /// The intermediate queries, as text (see [`observe::observe`]).
    queries: Vec<String>,
}

/// What the analysis of each present file answers, by path.
type State = BTreeMap<String, Observed>;

/// What the analysis of a whole workspace answers.
#[derive(Debug, PartialEq, Eq)]
struct Snapshot {
    files: State,
    /// The module graph, one line for each thing it states.
    modules: Vec<String>,
    /// The findings that belong to a compilation and to no file.
    compilation: Vec<String>,
}

/// The workspace's texts, in the order of their `FileId`s. A deleted file
/// keeps its slot.
struct Texts<'a>(Vec<(&'a str, Option<&'a str>)>);

fn language(path: &str) -> Language {
    match path.rsplit_once('.') {
        Some((_, "java")) => Language::Java,
        Some((_, "kt")) => Language::Kotlin,
        Some((_, "kts")) => Language::KotlinScript,
        _ => panic!("no language for {path}"),
    }
}

fn file_id(slot: usize) -> FileId {
    FileId::new(u32::try_from(slot).expect("a fixture has few files"))
}

impl<'a> Texts<'a> {
    fn present(&self) -> impl Iterator<Item = (usize, &'a str, &'a str)> + '_ {
        self.0
            .iter()
            .enumerate()
            .filter_map(|(slot, &(path, text))| Some((slot, path, text?)))
    }

    fn slot(&self, path: &str) -> Option<usize> {
        self.0.iter().position(|&(p, _)| p == path)
    }

    /// A database built from scratch on the present files.
    fn fresh(&self) -> TestDb {
        self.load(TestDb::new())
    }

    /// Add the present files to the empty `db` as its workspace.
    fn load(&self, mut db: TestDb) -> TestDb {
        // The harness addresses files by slot, so a deleted slot leaves a
        // hole in the `FileId`s rather than renumbering the files after it.
        let creations: Vec<VfsChange> = self
            .present()
            .map(|(slot, path, text)| create(slot, path, text))
            .collect();
        db.apply_vfs_changes(&creations);
        let files = self.present().map(|(slot, ..)| file_id(slot)).collect();
        let workspace = vlie_salsa::Workspace::new(db.db(), files);
        vlie_salsa::Db::set_workspace(db.db_mut(), workspace);
        db
    }

    fn snapshot(&self, db: &TestDb) -> Snapshot {
        Snapshot {
            files: self.observe(db),
            modules: observe::observe_modules(db),
            compilation: observe::observe_compilation(db),
        }
    }

    fn observe(&self, db: &TestDb) -> State {
        self.present()
            .map(|(slot, path, _)| {
                let file = db.db().lookup_file(file_id(slot)).expect("present file");
                (path.to_string(), observe::observe(db, file))
            })
            .collect()
    }

    /// Apply `step` to the texts and to `db`, as the VFS bridge and the
    /// workspace's membership update do.
    fn apply(&mut self, db: &mut TestDb, step: Step<'a>) {
        let change = match step {
            Step::Edit(path, text) => {
                let slot = self.slot(path).expect("an edited file exists");
                assert!(self.0[slot].1.is_some(), "{path} is deleted");
                self.0[slot].1 = Some(text);
                VfsChange::modify(file_id(slot), Arc::from(text), Durability::LOW)
            }
            Step::Create(path, text) => {
                let slot = self.slot(path).unwrap_or(self.0.len());
                if slot == self.0.len() {
                    self.0.push((path, None));
                }
                assert!(self.0[slot].1.is_none(), "{path} already exists");
                self.0[slot].1 = Some(text);
                create(slot, path, text)
            }
            Step::Delete(path) => {
                let slot = self.slot(path).expect("a deleted file exists");
                assert!(self.0[slot].1.take().is_some(), "{path} is deleted");
                VfsChange::delete(file_id(slot))
            }
        };
        db.apply_vfs_changes(&[change]);
        if !matches!(step, Step::Edit(..)) {
            let files: Arc<[FileId]> = self.present().map(|(slot, ..)| file_id(slot)).collect();
            let workspace = vlie_salsa::Db::workspace(db.db()).expect("a sealed workspace");
            salsa::Setter::to(workspace.set_files(db.db_mut()), files);
        }
    }
}

fn create(slot: usize, path: &str, text: &str) -> VfsChange {
    VfsChange::create(
        file_id(slot),
        Arc::from(text),
        language(path),
        path.into(),
        Durability::LOW,
    )
}

/// Assert that after each of `steps` on the workspace `files`, every file of
/// the incremental database answers as one of a fresh database on the same
/// texts does. Returns the state before the first step and after each step,
/// so a case can assert that it changed the answers it targets.
fn assert_incremental_matches_fresh<'a>(
    name: &str,
    files: &[(&'a str, &'a str)],
    steps: &[Step<'a>],
) -> Vec<State> {
    let texts = Texts(files.iter().map(|&(p, t)| (p, Some(t))).collect());
    assert_steps_match_fresh(name, texts, steps, |db| db)
        .into_iter()
        .map(|snapshot| snapshot.files)
        .collect()
}

/// [`assert_incremental_matches_fresh`] with the answers of the whole
/// workspace as well, on databases that `configure` gives what isn't a file.
fn assert_steps_match_fresh<'a>(
    name: &str,
    mut texts: Texts<'a>,
    steps: &[Step<'a>],
    configure: impl Fn(TestDb) -> TestDb,
) -> Vec<Snapshot> {
    let mut db = configure(texts.fresh());
    // Compute the first state, so every downstream memo is populated and has
    // something stale to serve.
    let mut states = vec![texts.snapshot(&db)];
    for (index, &step) in steps.iter().enumerate() {
        texts.apply(&mut db, step);
        let incremental = texts.snapshot(&db);
        let fresh = texts.snapshot(&configure(texts.fresh()));
        for (path, expected) in &fresh.files {
            assert_eq!(
                &incremental.files[path], expected,
                "[{name}] {path} disagrees with a fresh database after step {index}: {step:?}\n\
                 This is an incremental-only defect: a batch run cannot observe it."
            );
        }
        assert_eq!(
            incremental, fresh,
            "[{name}] the workspace disagrees with a fresh database after step {index}: {step:?}"
        );
        states.push(fresh);
    }
    states
}

/// The one-step sequence that edits the files `before` into `after`, returning
/// the observations of all files before and after. Both lists name the same
/// paths in the same order.
fn assert_files_edit(
    name: &str,
    before: &[(&str, &str)],
    after: &[(&str, &str)],
) -> (Vec<String>, Vec<String>) {
    assert_eq!(
        before.len(),
        after.len(),
        "[{name}] an edit keeps the files"
    );
    let steps: Vec<Step<'_>> = before
        .iter()
        .zip(after)
        .filter(|&(old, new)| {
            assert_eq!(old.0, new.0, "[{name}] an edit keeps each file's path");
            old.1 != new.1
        })
        .map(|(_, &(path, text))| Step::Edit(path, text))
        .collect();
    assert_eq!(steps.len(), 1, "[{name}] an edit changes one file");
    let mut states = assert_incremental_matches_fresh(name, before, &steps)
        .into_iter()
        .map(|state| state.into_values().flat_map(|o| o.queries).collect());
    let before = states.next().expect("the first state");
    (before, states.next().expect("the state after the edit"))
}

/// [`assert_files_edit`] of one Java file.
fn assert_java_edit(name: &str, before: &str, after: &str) -> (Vec<String>, Vec<String>) {
    let path = "src/File0.java";
    assert_files_edit(name, &[(path, before)], &[(path, after)])
}

/// [`assert_files_edit`] of one Kotlin file.
fn assert_kotlin_edit(name: &str, before: &str, after: &str) -> (Vec<String>, Vec<String>) {
    let path = "src/File0.kt";
    assert_files_edit(name, &[(path, before)], &[(path, after)])
}

/// A one-step edit of a `language` file among the unchanged Java files
/// `dependencies`, returning the edited file's observations before and after.
fn target_edit(
    name: &str,
    language: Language,
    before: &str,
    after: &str,
    dependencies: &[&str],
) -> (Vec<String>, Vec<String>) {
    let target = match language {
        Language::Java => "src/Main.java",
        Language::Kotlin => "src/Main.kt",
        Language::KotlinScript => "src/main.kts",
        other => panic!("no fixture path for {other:?}"),
    };
    let paths: Vec<String> = (0..dependencies.len())
        .map(|i| format!("src/Dependency{i}.java"))
        .collect();
    let mut files: Vec<(&str, &str)> = paths
        .iter()
        .map(String::as_str)
        .zip(dependencies.iter().copied())
        .collect();
    files.push((target, before));
    let mut states = assert_incremental_matches_fresh(name, &files, &[Step::Edit(target, after)])
        .into_iter()
        .map(|mut state| state.remove(target).expect("the edited file").queries);
    let before = states.next().expect("the first state");
    (before, states.next().expect("the state after the edit"))
}

/// Raising the availability level runs no query again, on any file of a mixed
/// workspace (REQ-1035).
#[test]
fn raising_availability_keeps_every_memo() {
    use AvailabilityLevel::{FullSemantic, FullyParsed, Lexical, OpenFilesParsed};
    let texts = Texts(vec![
        (
            "src/Base.java",
            Some("class Base { int value() { return 1; } }"),
        ),
        (
            "src/Use.kt",
            Some("fun f(): Boolean { val b: Boolean = Base().value(); return b }"),
        ),
    ]);
    let logs = Arc::new(parking_lot::Mutex::new(None));
    let mut db = texts.load(TestDb::with_logs_at(logs.clone(), Lexical));
    *logs.lock() = Some(Vec::new());
    let observed = texts.observe(&db);
    let computed = logs.lock().replace(Vec::new()).expect("a recording log");
    assert!(!computed.is_empty(), "the log records executed queries");
    for level in [OpenFilesParsed, FullyParsed, FullSemantic] {
        db.db_mut().set_availability(level);
        assert_eq!(texts.observe(&db), observed, "{level:?}");
        let rerun = logs.lock().replace(Vec::new()).expect("a recording log");
        assert!(rerun.is_empty(), "{level:?} ran {rerun:#?}");
    }
}
