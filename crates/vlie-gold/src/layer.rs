// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The one entry point every layer crate runs its gold tree through.
//!
//! Each layer crate owns one tree, `tests/layers/<layer>/<lang>/`, and renders
//! only its own dump there (REQ-9407), so a change to one layer's output
//! rewrites only that layer's golds. The crate passes [`run_layer_tree`] a
//! render function; this module discovers the fixtures, loads each into a
//! test database through [`GoldWriter`], and compares the result with its
//! sidecar, so no layer crate has a source loader or database setup of its own
//! (REQ-9421).
//!
//! A fixture `Name.<lang>` has the sidecar `Name.<lang>.<dump>.gold`, which
//! starts with `## Source` and follows it with the dump. The dump name is part
//! of the sidecar because two crates, `vlie-def` and `vlie-hir`, share the
//! `items` tree and each writes its own gold beside the fixture.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use libtest_mimic::{Arguments, Failed, Trial};
use vlie_common::Language;

use crate::{GoldWriter, fixture_trial, unwind};

/// The workspace root, resolved at runtime from the current working directory
/// so CoW-seeded worktrees and relocated CI binaries read the active checkout
/// instead of a donor `CARGO_MANIFEST_DIR`, falling back to compile-time
/// `CARGO_MANIFEST_DIR` when run outside the repository (ADR-0874).
pub fn workspace_root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        if let Ok(cwd) = std::env::current_dir() {
            for ancestor in cwd.ancestors() {
                if ancestor.join("Cargo.toml").is_file()
                    && ancestor.join("tests").join("diagnostics").is_dir()
                {
                    return ancestor.to_path_buf();
                }
            }
        }
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .expect("workspace root not found")
            .to_path_buf()
    })
}

/// The language a fixture's extension names, or `None` for a file that is no
/// fixture, such as a `.gold` sidecar or a `README.md`.
pub fn fixture_language(path: &Path) -> Option<Language> {
    match path.extension().and_then(|e| e.to_str()) {
        Some("java") => Some(Language::Java),
        Some("kt") => Some(Language::Kotlin),
        Some("kts") => Some(Language::KotlinScript),
        _ => None,
    }
}

/// Directory structure beneath a gold tree's root.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TreeDepth {
    /// A fixture belongs directly to its language directory.
    Flat,
    /// A fixture belongs to a group within its language directory.
    Grouped,
    /// The shared items tree has both flat and grouped fixtures.
    FlatOrGrouped,
}

/// The layout a gold tree requires of every file beneath its root.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TreeLayout<'a> {
    /// Required directory structure between the tree root and each fixture.
    pub depth: TreeDepth,
    /// Allowed sidecar suffixes appended to an existing fixture file name
    /// (for example `&[".gold"]` or `&[".items.gold", ".hir.gold"]`).
    pub sidecar_suffixes: &'a [&'a str],
    /// Relative paths (using `/` separators) allowed to have an extension of
    /// the other language inside their `<lang>` tree.
    pub cross_language_exceptions: &'a [&'a str],
}

/// Every fixture under `dir`, recursively, sorted so test order is stable.
///
/// # Panics
///
/// Panics when `dir` or any subdirectory beneath it cannot be read.
pub fn collect_fixtures(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut errors = Vec::new();
    walk_tree(dir, &mut out, &mut errors);
    assert!(
        errors.is_empty(),
        "failed to read fixtures under {}:\n{}",
        dir.display(),
        errors.join("\n")
    );
    out.retain(|path| fixture_language(path).is_some());
    out
}

fn walk_tree(dir: &Path, files: &mut Vec<PathBuf>, errors: &mut Vec<String>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            errors.push(format!("cannot read directory {}: {error}", dir.display()));
            return;
        }
    };
    let mut paths = Vec::new();
    for entry in entries {
        match entry {
            Ok(entry) => paths.push(entry.path()),
            Err(error) => errors.push(format!("cannot read entry in {}: {error}", dir.display())),
        }
    }
    paths.sort();
    for path in paths {
        if path.is_dir() {
            walk_tree(&path, files, errors);
        } else {
            files.push(path);
        }
    }
}

/// Discovers every fixture under `root` and validates that every file beneath
/// `root` conforms to `layout`: no unreadable directories or entries, no
/// misplaced files outside the allowed language and group directories, no
/// fixtures in the wrong `<lang>` tree (unless explicitly exempted), and no
/// orphaned or unexpected sidecars (`README.md` at `root` excepted).
///
/// # Errors
///
/// Returns every unreadable entry and misplaced file found under `root`.
pub fn discover_fixtures(root: &Path, layout: TreeLayout<'_>) -> Result<Vec<PathBuf>, Vec<String>> {
    let mut files = Vec::new();
    let mut errors = Vec::new();
    walk_tree(root, &mut files, &mut errors);

    let mut fixtures = Vec::new();
    let mut fixture_set = BTreeSet::new();
    let mut pending_non_fixtures = Vec::new();

    for path in files {
        let Ok(rel) = path.strip_prefix(root) else {
            errors.push(format!(
                "{} lies outside {}",
                path.display(),
                root.display()
            ));
            continue;
        };
        let parts: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        if parts.len() == 1 && parts[0] == "README.md" {
            continue;
        }
        let rel_slash = parts.join("/");
        let (valid_depth, expected) = match layout.depth {
            TreeDepth::Flat => (parts.len() == 2, "<lang>/<file>"),
            TreeDepth::Grouped => (parts.len() == 3, "<lang>/<group>/<file>"),
            TreeDepth::FlatOrGrouped => (
                matches!(parts.len(), 2 | 3),
                "<lang>/<file> or <lang>/<group>/<file>",
            ),
        };
        if !valid_depth {
            errors.push(format!(
                "misplaced file `{rel_slash}` under {}: expected `{expected}`",
                root.display()
            ));
            continue;
        }
        let lang_dir = parts[0].as_str();
        if !matches!(lang_dir, "java" | "kotlin") {
            errors.push(format!(
                "misplaced file `{rel_slash}` under {}: unknown language directory `{lang_dir}`",
                root.display()
            ));
            continue;
        }
        if let Some(language) = fixture_language(&path) {
            let expected_lang = match lang_dir {
                "java" => language == Language::Java,
                "kotlin" => matches!(language, Language::Kotlin | Language::KotlinScript),
                _ => false,
            };
            if expected_lang
                || layout
                    .cross_language_exceptions
                    .contains(&rel_slash.as_str())
            {
                fixture_set.insert(path.clone());
                fixtures.push(path);
            } else {
                errors.push(format!(
                    "misplaced fixture `{rel_slash}` under {}: {language:?} fixture is in the `{lang_dir}` tree",
                    root.display()
                ));
            }
        } else {
            pending_non_fixtures.push((path, rel_slash));
        }
    }

    for (path, rel_slash) in pending_non_fixtures {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let matched_sidecar = layout.sidecar_suffixes.iter().find_map(|suffix| {
            let base = name.strip_suffix(suffix)?;
            let base_path = path.with_file_name(base);
            Some(base_path)
        });
        match matched_sidecar {
            Some(base_path) if fixture_set.contains(&base_path) => {}
            Some(_) => errors.push(format!(
                "orphaned sidecar `{rel_slash}` under {}: matching fixture does not exist",
                root.display()
            )),
            None => errors.push(format!(
                "unexpected file `{rel_slash}` under {}: not a fixture or allowed sidecar ({:?})",
                root.display(),
                layout.sidecar_suffixes
            )),
        }
    }

    if errors.is_empty() {
        fixtures.sort();
        Ok(fixtures)
    } else {
        Err(errors)
    }
}

/// Discovers every multi-file project directory under `root` (for example
/// `tests/projects/`) and checks that neither `root` nor any project directory
/// contains unreadable entries or unexpected files.
///
/// # Errors
///
/// Returns every unreadable entry, misplaced file, or empty project directory.
pub fn discover_projects(root: &Path) -> Result<Vec<PathBuf>, Vec<String>> {
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) => {
            return Err(vec![format!(
                "cannot read projects directory {}: {error}",
                root.display()
            )]);
        }
    };
    let mut errors = Vec::new();
    let mut dirs = Vec::new();
    for entry in entries {
        match entry {
            Ok(entry) => {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.file_name().and_then(|n| n.to_str()) != Some("README.md") {
                    errors.push(format!(
                        "unexpected file {} under {}: expected project subdirectories",
                        path.display(),
                        root.display()
                    ));
                }
            }
            Err(error) => errors.push(format!("cannot read entry in {}: {error}", root.display())),
        }
    }
    dirs.sort();
    for dir in &dirs {
        let sub_entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) => {
                errors.push(format!(
                    "cannot read project directory {}: {error}",
                    dir.display()
                ));
                continue;
            }
        };
        let mut has_source = false;
        for entry in sub_entries {
            match entry {
                Ok(entry) => {
                    let path = entry.path();
                    if path.is_dir() {
                        errors.push(format!(
                            "unexpected subdirectory {} in project {}",
                            path.display(),
                            dir.display()
                        ));
                    } else if fixture_language(&path).is_some() {
                        has_source = true;
                    } else if !matches!(
                        path.file_name().and_then(|n| n.to_str()),
                        Some("project.gold" | "README.md")
                    ) {
                        errors.push(format!(
                            "unexpected file {} in project {}: expected Java/Kotlin sources or project.gold",
                            path.display(),
                            dir.display()
                        ));
                    }
                }
                Err(error) => {
                    errors.push(format!("cannot read entry in {}: {error}", dir.display()));
                }
            }
        }
        if !has_source {
            errors.push(format!(
                "project directory {} contains no Java or Kotlin source files",
                dir.display()
            ));
        }
    }
    if errors.is_empty() {
        Ok(dirs)
    } else {
        Err(errors)
    }
}

/// A fixture's test name: its path from the workspace root with `/`
/// separators, so a failing name pastes straight back into a path.
pub fn trial_name(fixture: &Path) -> String {
    fixture
        .strip_prefix(workspace_root())
        .unwrap_or(fixture)
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/")
}

/// The fixtures a run of the diagnostics and pipeline trees is limited to, by
/// their [`trial_name`]s, or all of them. The layer trees always run whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection(Option<BTreeSet<String>>);

impl Selection {
    /// Every fixture.
    pub fn all() -> Self {
        Self(None)
    }

    /// The fixtures listed in the file `VLIE_GOLD_ONLY` names, one
    /// [`trial_name`] on each line, or every fixture without the variable.
    /// `cargo xtask verify --fast` and each gold job of CI set it.
    ///
    /// # Panics
    ///
    /// Panics when the file can't be read, because a run would otherwise pass
    /// with nothing tested.
    pub fn from_env() -> Self {
        let Some(list) = std::env::var_os("VLIE_GOLD_ONLY") else {
            return Self::all();
        };
        let text = std::fs::read_to_string(&list)
            .unwrap_or_else(|e| panic!("cannot read VLIE_GOLD_ONLY {list:?}: {e}"));
        text.lines().map(str::to_owned).collect()
    }

    /// Whether the fixture named `trial_name` runs.
    pub fn holds(&self, trial_name: &str) -> bool {
        self.0
            .as_ref()
            .is_none_or(|listed| listed.contains(trial_name))
    }
}

/// The fixtures of the names given, and no other.
impl FromIterator<String> for Selection {
    fn from_iter<I: IntoIterator<Item = String>>(names: I) -> Self {
        Self(Some(names.into_iter().collect()))
    }
}

/// Appends `suffix` to `fixture`'s file name: `Foo.java` and `.gold` give
/// `Foo.java.gold`.
pub fn sidecar(fixture: &Path, suffix: &str) -> PathBuf {
    let mut name = fixture.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Collect the `libtest_mimic` trials for the layer gold tree
/// `tests/layers/<layer>/`, prefixing each trial name with `<dump>::` so a
/// combined runner can filter one layer dump (such as `items` vs `hir`) even
/// when two dumps share one fixture directory (ADR-0874).
///
/// # Panics
///
/// Panics when the tree holds no fixture or contains misplaced, orphaned, or
/// unreadable files, because a misspelled layer or stray file would otherwise
/// pass unseen.
pub fn layer_trials(layer: &str, dump: &str, render: fn(&GoldWriter) -> String) -> Vec<Trial> {
    let root = workspace_root().join("tests/layers").join(layer);
    let suffix = format!(".{dump}.gold");
    let shared_suffixes = [".items.gold", ".hir.gold"];
    let single_suffix = [suffix.as_str()];
    let type_suffixes = [
        suffix.as_str(),
        vlie_common::inferred_types::TYPE_SIDECAR_SUFFIX,
    ];
    let sidecar_suffixes: &[&str] = if layer == "items" {
        &shared_suffixes
    } else if layer == "types" {
        &type_suffixes
    } else {
        &single_suffix
    };
    let fixtures = discover_fixtures(
        &root,
        TreeLayout {
            depth: if layer == "items" {
                TreeDepth::FlatOrGrouped
            } else {
                TreeDepth::Flat
            },
            sidecar_suffixes,
            cross_language_exceptions: &[],
        },
    )
    .unwrap_or_else(|errors| {
        panic!(
            "invalid gold tree layout under {}:\n{}",
            root.display(),
            errors.join("\n")
        )
    });
    assert!(
        !fixtures.is_empty(),
        "no gold fixtures found under {root:?}"
    );
    let prefix = format!("{dump}::");
    fixtures
        .into_iter()
        .map(|fixture| {
            let suffix = suffix.clone();
            let name = format!("{prefix}{}", trial_name(&fixture));
            fixture_trial(name, move || run_one(&fixture, &suffix, render))
        })
        .collect()
}

/// Run the gold tree `tests/layers/<layer>/` as one test per fixture and exit.
///
/// `render` returns the layer's dump for one loaded fixture, as sections that
/// each start with `\n## `. Every fixture's gold is `## Source` followed by
/// that dump, kept in `Name.<lang>.<dump>.gold`, and `UPDATE_EXPECT=1`
/// rewrites only those sidecars.
///
/// # Panics
///
/// Panics when the tree holds no fixture, because a misspelled layer would
/// otherwise pass with nothing tested.
pub fn run_layer_tree(layer: &str, dump: &str, render: fn(&GoldWriter) -> String) -> ! {
    let args = Arguments::from_args();
    let trials = layer_trials(layer, dump, render);
    libtest_mimic::run(&args, trials).exit()
}

fn run_one(fixture: &Path, suffix: &str, render: fn(&GoldWriter) -> String) -> Result<(), Failed> {
    let source = std::fs::read_to_string(fixture)
        .map_err(|e| Failed::from(format!("failed to read {fixture:?}: {e}")))?;
    let language = fixture_language(fixture)
        .ok_or_else(|| Failed::from(format!("{fixture:?} is no Java or Kotlin fixture")))?;
    let name = fixture
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| Failed::from(format!("{fixture:?} has no UTF-8 file name")))?;
    let writer =
        GoldWriter::try_new(&source, name, language).map_err(|e| Failed::from(e.to_string()))?;
    let mut output = writer.source_section();
    output.push_str(&render(&writer));
    let problems = if suffix == ".types.gold" {
        crate::type_records::check_required_fixture(fixture, source.as_bytes(), &writer)
    } else {
        Vec::new()
    };
    finish_gold_check(problems, || {
        assert_sidecar(&sidecar(fixture, suffix), &output);
    })
}

/// Compare a rendered gold with its sidecar, including source line endings.
///
/// `expect_test` normalizes CRLF when reading a sidecar. A gold includes the
/// fixture's verbatim source, so compare the exact text first and handle a
/// line-ending-only mismatch before delegating the remaining diffs to it.
///
/// # Panics
///
/// Panics on a mismatch unless `UPDATE_EXPECT` is set, or if writing the
/// updated sidecar fails.
pub fn assert_sidecar(path: &Path, actual: &str) {
    if let Ok(expected) = std::fs::read_to_string(path) {
        if expected == actual {
            return;
        }
        if expected.replace("\r\n", "\n") == actual {
            if std::env::var("UPDATE_EXPECT").is_ok() {
                std::fs::write(path, actual)
                    .unwrap_or_else(|e| panic!("writing {}: {e}", path.display()));
                return;
            }
            panic!(
                "gold {} differs in line endings. Run with UPDATE_EXPECT=1 to regenerate it.",
                path.display()
            );
        }
    }
    expect_test::expect_file![path].assert_eq(actual);
}

/// Run `check_gold` (`expect_test`'s sidecar comparison) and combine any
/// unwind with `problems` reported by the fixture's own checks, as
/// [`finish_check`] does.
pub fn finish_gold_check(problems: Vec<String>, check_gold: impl FnOnce()) -> Result<(), Failed> {
    finish_check(problems, || {
        check_gold();
        Ok(())
    })
}

/// Run the last `check` of a fixture and report its failure together with the
/// `problems` the checks before it found.
///
/// On a snapshot mismatch `expect_test` prints the diff itself and unwinds
/// with `Box::new(())` via `resume_unwind`. When `problems` is empty, any
/// unwind is re-raised unchanged; when `problems` is non-empty, a gold
/// mismatch appends one summary line whereas an unexpected panic preserves its
/// own message and place so real panics are never mislabeled as gold diffs.
pub fn finish_check(
    mut problems: Vec<String>,
    check: impl FnOnce() -> Result<(), Failed>,
) -> Result<(), Failed> {
    unwind::record_panics();
    // AssertUnwindSafe: whatever `check` captures is dropped with it, so
    // nothing reads it after an unwind.
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(check)) {
        Ok(outcome) if problems.is_empty() => return outcome,
        Ok(outcome) => {
            if let Err(failed) = outcome {
                problems.push(
                    failed
                        .message()
                        .unwrap_or("a check failed without a message")
                        .to_owned(),
                );
            }
        }
        Err(unwound) if problems.is_empty() => std::panic::resume_unwind(unwound),
        Err(unwound) if unwind::is_gold_mismatch(&*unwound) => {
            problems.push("the gold file differs as well; its diff is printed above".into());
        }
        Err(unwound) => problems.push(unwind::describe("the check", &*unwound)),
    }
    Err(Failed::from(problems.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn simulate_mismatch() {
        // `expect_test`'s `Runtime::panic` unwinds with `Box::new(())`.
        std::panic::resume_unwind(Box::new(()));
    }

    #[test]
    fn finish_gold_check_passes_when_neither_fixture_nor_gold_fails() {
        assert!(finish_gold_check(Vec::new(), || {}).is_ok());
    }

    #[test]
    fn finish_gold_check_reports_a_fixture_problem_alone() {
        let err = finish_gold_check(vec!["J01001@1:1 is reported but not stated".into()], || {})
            .expect_err("fixture problem alone must fail");
        assert_eq!(err.message(), Some("J01001@1:1 is reported but not stated"));
    }

    #[test]
    fn finish_gold_check_reraises_a_gold_mismatch_alone() {
        let caught = std::panic::catch_unwind(|| {
            let _ = finish_gold_check(Vec::new(), simulate_mismatch);
        })
        .expect_err("gold mismatch alone must unwind unchanged");
        assert!(unwind::is_gold_mismatch(&*caught));

        if std::env::var_os("UPDATE_EXPECT").is_none() {
            let tmp = std::env::temp_dir().join(format!(
                "vlie-gold-mismatch-alone-{}.gold",
                std::process::id()
            ));
            std::fs::write(&tmp, "expected text\n").unwrap();
            let real_caught = std::panic::catch_unwind(|| {
                let _ = finish_gold_check(Vec::new(), || {
                    expect_test::expect_file![&tmp].assert_eq("actual text\n");
                });
            })
            .expect_err("ExpectFile mismatch must unwind");
            let _ = std::fs::remove_file(&tmp);
            assert!(
                unwind::is_gold_mismatch(&*real_caught),
                "ExpectFile mismatch payload must be recognized"
            );
        }
    }

    #[test]
    fn finish_gold_check_combines_a_fixture_problem_and_a_gold_mismatch() {
        let err = finish_gold_check(
            vec!["the fixture states no expectation".into()],
            simulate_mismatch,
        )
        .expect_err("combined problem and mismatch must fail");
        assert_eq!(
            err.message(),
            Some(
                "the fixture states no expectation\n\
                 the gold file differs as well; its diff is printed above"
            )
        );
    }

    #[test]
    fn finish_gold_check_preserves_unexpected_panic_details_beside_fixture_problems() {
        let err = finish_gold_check(vec!["stale verdict".into()], || {
            panic!("failed to write sidecar: permission denied")
        })
        .expect_err("unexpected panic must fail");
        let msg = err.message().unwrap_or_default();
        assert!(msg.contains("stale verdict"), "{msg}");
        assert!(
            msg.contains(&format!("the check panicked at {}:", file!())),
            "{msg}"
        );
        assert!(
            msg.ends_with(":\nfailed to write sidecar: permission denied"),
            "{msg}"
        );
        assert!(
            !msg.contains("the gold file differs as well"),
            "unexpected panic must not be mislabeled a gold mismatch: {msg}"
        );

        let non_string = finish_gold_check(vec!["stale verdict".into()], || {
            std::panic::resume_unwind(Box::new(42_u32));
        })
        .expect_err("non-string panic must fail");
        let non_string_msg = non_string.message().unwrap_or_default();
        assert!(
            non_string_msg.contains("the check panicked with no message"),
            "{non_string_msg}"
        );
    }

    #[test]
    fn finish_check_reports_earlier_problems_beside_a_failure_a_panic_and_a_mismatch() {
        let earlier = || vec!["the judgements disagree".to_owned()];
        let message = |outcome: Result<(), Failed>| {
            let failed = outcome.expect_err("an earlier problem must fail the fixture");
            failed.message().unwrap_or_default().to_owned()
        };
        assert_eq!(
            message(finish_check(earlier(), || Ok(()))),
            "the judgements disagree"
        );
        assert_eq!(
            message(finish_check(earlier(), || Err("J01001@1:1".into()))),
            "the judgements disagree\nJ01001@1:1"
        );
        let panicked = message(finish_check(earlier(), || panic!("no type")));
        assert!(
            panicked.starts_with("the judgements disagree\nthe check panicked at "),
            "{panicked}"
        );
        assert!(panicked.ends_with(":\nno type"), "{panicked}");
        // The check of a gold inside it raises a mismatch it has alone.
        assert_eq!(
            message(finish_check(earlier(), || finish_gold_check(
                Vec::new(),
                simulate_mismatch
            ))),
            "the judgements disagree\nthe gold file differs as well; its diff is printed above"
        );
        assert_eq!(
            message(finish_check(Vec::new(), || Err("J01001@1:1".into()))),
            "J01001@1:1"
        );
    }

    struct TempTree(PathBuf);

    impl TempTree {
        fn new(label: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("vlie-gold-layout-{}-{label}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn write(&self, rel: &str, text: &str) {
            let path = self.0.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
    }

    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn discover_fixtures_accepts_valid_diagnostics_and_layer_trees() {
        let diag = TempTree::new("valid-diag");
        diag.write("README.md", "docs\n");
        diag.write("java/01-syntax/A.java", "class A {}\n");
        diag.write("java/01-syntax/A.java.gold", "## Source\n");
        diag.write("java/33-compilation/MissingKotlinStdlib.kt", "class M\n");
        diag.write(
            "java/33-compilation/MissingKotlinStdlib.kt.gold",
            "## Source\n",
        );
        diag.write("kotlin/01-syntax/B.kt", "class B\n");
        diag.write("kotlin/01-syntax/B.kt.gold", "## Source\n");
        diag.write("kotlin/01-syntax/S.kts", "val x = 1\n");
        diag.write("kotlin/01-syntax/S.kts.gold", "## Source\n");

        let found = discover_fixtures(
            &diag.0,
            TreeLayout {
                depth: TreeDepth::Grouped,
                sidecar_suffixes: &[".gold"],
                cross_language_exceptions: &["java/33-compilation/MissingKotlinStdlib.kt"],
            },
        )
        .expect("valid diagnostics tree");
        assert_eq!(found.len(), 4);

        let layers = TempTree::new("valid-layers");
        layers.write("java/A.java", "class A {}\n");
        layers.write("java/A.java.items.gold", "## Source\n");
        layers.write("java/A.java.hir.gold", "## Source\n");
        layers.write("kotlin/B.kt", "class B\n");
        layers.write("kotlin/B.kt.items.gold", "## Source\n");
        let found = discover_fixtures(
            &layers.0,
            TreeLayout {
                depth: TreeDepth::Flat,
                sidecar_suffixes: &[".items.gold", ".hir.gold"],
                cross_language_exceptions: &[],
            },
        )
        .expect("valid shared layer tree");
        assert_eq!(found.len(), 2);

        layers.write("java/collector_headers/C.java", "class C {}\n");
        layers.write("java/collector_headers/C.java.items.gold", "## Source\n");
        layers.write("kotlin/declaration_views/D.kt", "class D\n");
        layers.write("kotlin/declaration_views/D.kt.hir.gold", "## Source\n");
        let layout = TreeLayout {
            depth: TreeDepth::FlatOrGrouped,
            sidecar_suffixes: &[".items.gold", ".hir.gold"],
            cross_language_exceptions: &[],
        };
        let found = discover_fixtures(&layers.0, layout).expect("valid grouped items tree");
        assert_eq!(found.len(), 4);
        layers.write("java/collector_headers/nested/E.java", "class E {}\n");
        layers.write(
            "kotlin/declaration_views/Orphan.kt.items.gold",
            "## Source\n",
        );
        let errors = discover_fixtures(&layers.0, layout).expect_err("invalid grouped items tree");
        assert_eq!(errors.len(), 2);
        assert!(errors.iter().any(|error| error.contains("misplaced file")));
        assert!(
            errors
                .iter()
                .any(|error| error.contains("orphaned sidecar"))
        );
    }

    #[test]
    fn discover_fixtures_reports_misplaced_orphaned_and_unreadable_entries() {
        let tree = TempTree::new("invalid-diag");
        tree.write("java/01-syntax/Good.java", "class Good {}\n");
        tree.write("java/01-syntax/Good.java.gold", "## Source\n");
        tree.write("java/01-syntax/Orphan.java.gold", "## Source\n");
        tree.write("java/01-syntax/WrongLang.kt", "class Wrong\n");
        tree.write("kotlin/01-syntax/WrongLang.java", "class Wrong {}\n");
        tree.write("java/OutsideGroup.java", "class Out {}\n");
        tree.write("java/01-syntax/nested/TooDeep.java", "class Deep {}\n");
        tree.write("java/01-syntax/notes.txt", "stray\n");
        tree.write("scala/01-syntax/Other.java", "class Other {}\n");

        let errors = discover_fixtures(
            &tree.0,
            TreeLayout {
                depth: TreeDepth::Grouped,
                sidecar_suffixes: &[".gold"],
                cross_language_exceptions: &[],
            },
        )
        .expect_err("invalid tree must fail");
        let joined = errors.join("\n");
        for expected in [
            "orphaned sidecar `java/01-syntax/Orphan.java.gold`",
            "misplaced fixture `java/01-syntax/WrongLang.kt`",
            "misplaced fixture `kotlin/01-syntax/WrongLang.java`",
            "misplaced file `java/OutsideGroup.java`",
            "misplaced file `java/01-syntax/nested/TooDeep.java`",
            "unexpected file `java/01-syntax/notes.txt`",
            "unknown language directory `scala`",
        ] {
            assert!(
                joined.contains(expected),
                "missing {expected:?} in:\n{joined}"
            );
        }

        let missing = discover_fixtures(
            &tree.0.join("does-not-exist"),
            TreeLayout {
                depth: TreeDepth::Grouped,
                sidecar_suffixes: &[".gold"],
                cross_language_exceptions: &[],
            },
        )
        .expect_err("missing root must fail");
        assert!(missing[0].contains("cannot read directory"), "{missing:?}");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let locked_root = TempTree::new("unreadable-dir");
            let locked = locked_root.0.join("java/01-syntax");
            std::fs::create_dir_all(&locked).unwrap();
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
            // Root (uid 0) bypasses 0o000 permissions, so only assert when read_dir fails.
            let actually_unreadable = std::fs::read_dir(&locked).is_err();
            let result = discover_fixtures(
                &locked_root.0,
                TreeLayout {
                    depth: TreeDepth::Grouped,
                    sidecar_suffixes: &[".gold"],
                    cross_language_exceptions: &[],
                },
            );
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
            if actually_unreadable {
                let errs = result.expect_err("unreadable directory must fail");
                assert!(errs[0].contains("cannot read directory"), "{errs:?}");
            }
        }
    }

    #[test]
    fn discover_projects_finds_every_directory_and_rejects_misplaced_files() {
        let valid = TempTree::new("valid-projects");
        valid.write("alpha/A.java", "class A {}\n");
        valid.write("alpha/project.gold", "## Source\n");
        valid.write("beta/B.kt", "class B\n");
        valid.write("beta/project.gold", "## Source\n");
        let found = discover_projects(&valid.0).expect("valid projects");
        assert_eq!(found, vec![valid.0.join("alpha"), valid.0.join("beta")]);

        let invalid = TempTree::new("invalid-projects");
        invalid.write("stray.txt", "oops\n");
        invalid.write("empty/project.gold", "## Source\n");
        invalid.write("bad/A.java", "class A {}\n");
        invalid.write("bad/notes.txt", "stray\n");
        let errors = discover_projects(&invalid.0).expect_err("invalid projects must fail");
        let joined = errors.join("\n");
        assert!(joined.contains("stray.txt"), "{joined}");
        assert!(joined.contains("contains no Java or Kotlin"), "{joined}");
        assert!(joined.contains("notes.txt"), "{joined}");
    }
}
