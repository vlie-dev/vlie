// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The trials of the `diagnostics` binary: which fixtures it checks, and
//! what each trial checks. It is a module of its own so that the `meta`
//! binary tests the choice without running a fixture.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use vlie_common::Language;
use vlie_gold::annotations::AFTER_EDIT;
use vlie_gold::layer::{
    Selection, TreeDepth, TreeLayout, discover_fixtures, fixture_language, trial_name,
    workspace_root,
};

/// The two gold trees and how each renders its fixtures.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
enum Tree {
    /// `tests/diagnostics/`: fixtures grouped by diagnostic theme, whose gold
    /// holds the source and the diagnostics only.
    Diagnostics,
    /// `tests/pipeline/`: valid-program fixtures grouped by language feature,
    /// whose gold renders every layer.
    Pipeline,
}

impl Tree {
    fn dir(self) -> &'static str {
        match self {
            Tree::Diagnostics => "tests/diagnostics",
            Tree::Pipeline => "tests/pipeline",
        }
    }

    /// Every fixture of the tree, in a stable order.
    fn fixtures(self) -> Vec<PathBuf> {
        let root = workspace_root().join(self.dir());
        // `J33062` (`missing-kotlin-stdlib`) is a Java theme-33 workspace
        // diagnostic that requires a Kotlin compilation to fire.
        let cross_language_exceptions: &[&str] = match self {
            Tree::Diagnostics => &["java/33-compilation/MissingKotlinStdlib.kt"],
            Tree::Pipeline => &[],
        };
        let fixtures = discover_fixtures(
            &root,
            TreeLayout {
                depth: TreeDepth::Grouped,
                sidecar_suffixes: &[".gold", vlie_common::inferred_types::TYPE_SIDECAR_SUFFIX],
                cross_language_exceptions,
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
        fixtures
    }
}

/// Which diagnostics fixtures get `edit::` incremental trials.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum EditMode {
    /// Every diagnostics fixture gets an `edit::` trial (CI and default).
    Full,
    /// Every 10th fixture, every fixture with `// ===== after edit`, and of the
    /// rest the first single-file and the first multi-file one of each theme.
    Sample,
    /// Only fixtures declaring explicit `// ===== after edit` sections.
    Stated,
    /// Skip `edit::` trials.
    None,
}

/// What a trial checks of its fixture.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Check {
    /// The diagnostics against the annotations, the verdict and the gold, and
    /// the agreement of the control-flow stages, with `reachability` the two
    /// judgements of JLS 14.22 over the fixture's Java files too.
    Diagnostics { reachability: bool },
    /// The diagnostics after edits against a fresh analysis.
    Edits,
    /// Every layer of a valid program against its gold.
    Pipeline,
}

/// One trial of the `diagnostics` binary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct GoldTrial {
    pub(super) name: String,
    pub(super) fixture: PathBuf,
    pub(super) check: Check,
}

/// The trials of the fixtures `selection` holds.
///
/// # Panics
///
/// Panics when it holds none of them or lists a name that is no fixture,
/// because a run would otherwise pass with that fixture untested.
pub(super) fn gold_trials(mode: EditMode, selection: &Selection) -> Vec<GoldTrial> {
    let mut trials = Vec::new();
    let mut known = BTreeSet::new();
    let mut edited = EditedFixtures::new(mode);
    for tree in [Tree::Diagnostics, Tree::Pipeline] {
        for (idx, fixture) in tree.fixtures().into_iter().enumerate() {
            let name = trial_name(&fixture);
            // The sample of edited fixtures is the same whatever is selected.
            let edits = tree == Tree::Diagnostics && edited.include(&fixture, idx);
            known.insert(name.clone());
            if !selection.holds(&name) {
                continue;
            }
            if edits {
                trials.push(GoldTrial {
                    name: format!("edit::{name}"),
                    fixture: fixture.clone(),
                    check: Check::Edits,
                });
            }
            let check = match tree {
                Tree::Diagnostics => Check::Diagnostics {
                    reachability: fixture_language(&fixture) == Some(Language::Java),
                },
                Tree::Pipeline => Check::Pipeline,
            };
            trials.push(GoldTrial {
                name,
                fixture,
                check,
            });
        }
    }
    let unknown = selection.unknown(&known);
    assert!(
        unknown.is_empty(),
        "the selection lists what is no fixture of the diagnostics and pipeline trees:\n{}",
        unknown.join("\n")
    );
    assert!(
        !trials.is_empty(),
        "the selection holds no fixture of the diagnostics and pipeline trees: {selection:?}"
    );
    trials
}

/// Chooses the diagnostics fixtures with an `edit::` trial, over all of them
/// in their sorted order.
pub(super) struct EditedFixtures {
    mode: EditMode,
    /// The themes a single-file fixture was chosen for.
    seen_single: BTreeSet<PathBuf>,
    /// The themes a multi-file fixture was chosen for.
    seen_multi: BTreeSet<PathBuf>,
}

impl EditedFixtures {
    pub(super) fn new(mode: EditMode) -> Self {
        Self {
            mode,
            seen_single: BTreeSet::new(),
            seen_multi: BTreeSet::new(),
        }
    }

    /// Whether `fixture`, at the sorted index `idx`, gets an `edit::` trial.
    ///
    /// # Panics
    ///
    /// Panics when a mode that reads the fixture can't.
    pub(super) fn include(&mut self, fixture: &Path, idx: usize) -> bool {
        match self.mode {
            EditMode::Full => true,
            EditMode::None => false,
            EditMode::Stated => text_of(fixture).contains(AFTER_EDIT),
            EditMode::Sample => {
                if idx.is_multiple_of(10) {
                    return true;
                }
                let text = text_of(fixture);
                if text.contains(AFTER_EDIT) {
                    return true;
                }
                let theme = fixture.parent().unwrap_or(fixture).to_path_buf();
                if text.contains("// ===== file:") {
                    self.seen_multi.insert(theme)
                } else {
                    self.seen_single.insert(theme)
                }
            }
        }
    }
}

/// The fixture's text in its own encoding, which its markers are written in.
fn text_of(fixture: &Path) -> String {
    vlie_gold::read_fixture(fixture)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", fixture.display()))
}
