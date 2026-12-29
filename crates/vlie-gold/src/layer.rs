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

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use libtest_mimic::{Arguments, Failed, Trial};
use vlie_common::Language;

use crate::{GoldWriter, fixture_trial};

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

/// Every fixture under `dir`, recursively, sorted so test order is stable.
pub fn collect_fixtures(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    collect_into(dir, &mut out);
    out
}

fn collect_into(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_into(&path, out);
        } else if fixture_language(&path).is_some() {
            out.push(path);
        }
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

/// Keeps the trials of the fixtures listed in the file `VLIE_GOLD_ONLY` names,
/// one [`trial_name`] on each line. Without the variable every trial stays.
/// `cargo xtask verify --fast` sets it.
///
/// # Panics
///
/// Panics when the file can't be read, because a run would otherwise pass
/// with nothing tested.
pub fn retain_listed(trials: &mut Vec<Trial>) {
    let Some(list) = std::env::var_os("VLIE_GOLD_ONLY") else {
        return;
    };
    let text = std::fs::read_to_string(&list)
        .unwrap_or_else(|e| panic!("cannot read VLIE_GOLD_ONLY {list:?}: {e}"));
    let listed: std::collections::BTreeSet<&str> = text.lines().collect();
    trials.retain(|trial| {
        let name = trial.name();
        listed.contains(name.rsplit_once("::").map_or(name, |(_, path)| path))
    });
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
/// Panics when the tree holds no fixture, because a misspelled layer would
/// otherwise pass with nothing tested.
pub fn layer_trials(layer: &str, dump: &str, render: fn(&GoldWriter) -> String) -> Vec<Trial> {
    let root = workspace_root().join("tests/layers").join(layer);
    let fixtures = collect_fixtures(&root);
    assert!(
        !fixtures.is_empty(),
        "no gold fixtures found under {root:?}"
    );
    let suffix = format!(".{dump}.gold");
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
    assert_sidecar(&sidecar(fixture, suffix), &output);
    Ok(())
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
/// unwind with `problems` reported by the fixture's own checks.
///
/// On a snapshot mismatch `expect_test` prints the diff itself and unwinds
/// with `Box::new(())` via `resume_unwind`. When `problems` is empty, any
/// unwind is re-raised unchanged; when `problems` is non-empty, a gold
/// mismatch appends one summary line whereas an unexpected panic preserves its
/// own payload message so real panics are never mislabeled as gold diffs.
pub fn finish_gold_check(
    mut problems: Vec<String>,
    check_gold: impl FnOnce(),
) -> Result<(), Failed> {
    // AssertUnwindSafe: `check_gold` only compares the rendered string against
    // the sidecar path; no captured mutable state is read after an unwind.
    let gold = std::panic::catch_unwind(std::panic::AssertUnwindSafe(check_gold));
    match gold {
        Ok(()) if problems.is_empty() => Ok(()),
        Ok(()) => Err(Failed::from(problems.join("\n"))),
        Err(unwind) if problems.is_empty() => std::panic::resume_unwind(unwind),
        Err(unwind) => {
            if is_expect_test_mismatch(&*unwind) {
                problems.push("the gold file differs as well; its diff is printed above".into());
            } else {
                problems.push(format!(
                    "gold check panicked: {}",
                    panic_payload_message(&*unwind)
                ));
            }
            Err(Failed::from(problems.join("\n")))
        }
    }
}

/// Whether `unwind` is `expect_test`'s silent snapshot-mismatch token
/// (`Box::new(())`).
pub fn is_expect_test_mismatch(unwind: &(dyn std::any::Any + Send)) -> bool {
    unwind.is::<()>()
}

/// Extract a human-readable message from a non-mismatch panic payload.
pub fn panic_payload_message(unwind: &(dyn std::any::Any + Send)) -> String {
    unwind
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| unwind.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_else(|| "unexpected non-string panic payload".to_owned())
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
        assert!(is_expect_test_mismatch(&*caught));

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
                is_expect_test_mismatch(&*real_caught),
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
            msg.contains("gold check panicked: failed to write sidecar: permission denied"),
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
            non_string_msg.contains("gold check panicked: unexpected non-string panic payload"),
            "{non_string_msg}"
        );
    }
}
