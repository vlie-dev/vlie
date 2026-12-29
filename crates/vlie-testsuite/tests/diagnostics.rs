// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Discovery runner for the diagnostics and pipeline gold trees.
//!
//! Walks `tests/diagnostics/<lang>/<MM-slug>/` and `tests/pipeline/<lang>/<feature>/`
//! and checks every `.java` / `.kt` fixture against its `<name>.<lang>.gold`
//! sidecar. A diagnostics gold holds `## Source` and a `## Diagnostics` block
//! from the authoritative `vlie_analysis::all_diagnostics` query, each range
//! shown as `line:column..line:column` (REQ-9406); the layer dumps live in the
//! layer trees under `tests/layers/`. A pipeline gold still renders every
//! layer after its diagnostics.
//!
//! A diagnostics fixture also fails when:
//!
//! - its annotations, its `//! at:` positions or its `//! expect: none` differ
//!   from what Vlie reports in either direction, whatever the gold records
//!   (REQ-9404, REQ-9439, ADR-0407);
//! - a diagnostic's range starts on whitespace or a comment (REQ-9408);
//! - its `//!` header or an annotation is malformed;
//! - it states no expectation at all, neither an annotation, an `at:`
//!   position nor `expect: none` (REQ-9403);
//! - every file it embeds is Java and its `//! verdict:` is missing, or was
//!   captured on other source text or with a javac other than the one
//!   `tests/oracle/reference.toml` pins (REQ-9423, REQ-9425); the message
//!   names the `cargo xtask verdict` command that records it again;
//! - such a fixture's diagnostics disagree with that verdict: in acceptance,
//!   in an error line, in the code on one, or in a recorded key no descriptor
//!   maps (REQ-9424, REQ-9428, `vlie_gold::compare_with_verdict`).
//!
//! `UPDATE_EXPECT=1` rewrites only the `.gold` sidecar and never the fixture,
//! so the header a person wrote is never blessed by a regeneration, and a
//! regenerated gold that contradicts it still fails (REQ-9405).
//!
//! Each fixture runs as its own [`libtest_mimic::Trial`] — a custom harness
//! (`harness = false` in `Cargo.toml`) — so one broken fixture reports its own
//! failure without hiding any other. Scope a run, or a regeneration, with a
//! substring filter on the test name, which is the fixture's path from the
//! workspace root:
//! `cargo test --workspace --test diagnostics -- 01-syntax`.

use std::path::Path;
use std::sync::OnceLock;

use libtest_mimic::{Arguments, Failed};
use vlie_common::{
    CompilerKeyMap, Language, Severity, Verdict, carries_javac_verdict, fixture_source_hash,
};
use vlie_gold::annotations::{match_expectations, parse_annotations};
use vlie_gold::layer::{
    collect_fixtures, fixture_language, retain_listed, sidecar, trial_name, workspace_root,
};
use vlie_gold::{
    Agreement, DecodedFixture, GoldWriter, LocatedDiagnostic, Mismatch, compare_with_verdict,
    decode_fixture, fixture_trial,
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
}

/// The fixture's bytes, its text decoded with its encoding (ADR-0546), and
/// its language.
fn load(fixture: &Path) -> Result<(Vec<u8>, DecodedFixture, Language), Failed> {
    let bytes = std::fs::read(fixture)
        .map_err(|e| Failed::from(format!("failed to read {fixture:?}: {e}")))?;
    let decoded = decode_fixture(&bytes);
    let language = fixture_language(fixture)
        .ok_or_else(|| Failed::from(format!("unexpected fixture extension for {fixture:?}")))?;
    Ok((bytes, decoded, language))
}

/// The fixture's file name, which its unmarked file is analyzed under.
fn file_name(fixture: &Path) -> Result<&str, Failed> {
    fixture
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| Failed::from(format!("{fixture:?} has no UTF-8 file name")))
}

/// The line that opens a stated edit: `// ===== after edit =====` for the
/// analyzed file, or `// ===== after edit: <name> =====` for another embedded
/// file.
const AFTER_EDIT: &str = "// ===== after edit";

/// One edit a fixture states: the file it changes, by marker name or `None`
/// for the analyzed file, and that file's whole text after the edit.
struct StatedEdit {
    file: Option<String>,
    text: String,
}

/// Splits a fixture into the text analyzed first and the edits it states
/// after it (REQ-9445).
fn split_edits(source: &str) -> Result<(&str, Vec<StatedEdit>), Failed> {
    let Some(start) = source
        .match_indices(AFTER_EDIT)
        .map(|(i, _)| i)
        .find(|&i| i == 0 || source.as_bytes()[i - 1] == b'\n')
    else {
        return Ok((source, Vec::new()));
    };
    let mut edits: Vec<StatedEdit> = Vec::new();
    for line in source[start..].split_inclusive('\n') {
        if let Some(rest) = line.trim_end().strip_prefix(AFTER_EDIT) {
            let rest = rest
                .strip_suffix("=====")
                .ok_or_else(|| Failed::from(format!("malformed edit marker {line:?}")))?;
            let file = rest
                .trim()
                .strip_prefix(':')
                .map(|name| name.trim().to_string());
            edits.push(StatedEdit {
                file,
                text: String::new(),
            });
        } else if let Some(edit) = edits.last_mut() {
            edit.text.push_str(line);
        }
    }
    Ok((&source[..start], edits))
}

/// The index in the writer's files of the file an edit changes.
fn edit_target(writer: &GoldWriter, edit: &StatedEdit) -> Result<usize, Failed> {
    match &edit.file {
        None => Ok(writer.files().len() - 1),
        Some(name) => writer
            .files()
            .iter()
            .position(|f| f.name.as_deref() == Some(name.as_str()))
            .ok_or_else(|| {
                Failed::from(format!(
                    "an edit names {name:?}, which no file marker declares"
                ))
            }),
    }
}

/// The javac version `tests/oracle/reference.toml` pins verdicts to.
fn reference_javac(release: Option<vlie_common::JavaVersion>) -> &'static str {
    static PINS: OnceLock<toml::Table> = OnceLock::new();
    let table = PINS.get_or_init(|| {
        let path = workspace_root().join("tests/oracle/reference.toml");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("reading {}: {e}", path.display()));
        toml::from_str(&text).unwrap_or_else(|e| panic!("parsing {}: {e}", path.display()))
    });
    let javac = &table["javac"];
    release
        .and_then(|level| javac.get("releases")?.get(level.0.to_string())?.as_str())
        .or_else(|| javac.get("version")?.as_str())
        .expect("reference.toml gives a javac version")
}

/// Why a Java fixture's recorded verdict can't be trusted, if it can't: it is
/// missing (REQ-9423), or was captured from other source text or with
/// another javac version than the reference (REQ-9425).
fn stale_verdict(fixture: &Path, whole: &[u8], writer: &GoldWriter) -> Option<String> {
    let rerun = format!("run `cargo xtask verdict {}`", trial_name(fixture));
    let Some(verdict) = &writer.header().verdict else {
        return Some(format!("the fixture records no javac verdict; {rerun}"));
    };
    let hash = fixture_source_hash(whole);
    let reference = reference_javac(writer.header().release.or(writer.header().source));
    if verdict.version != reference {
        return Some(format!(
            "the verdict was captured with javac {}, and the reference is {}; {rerun}",
            verdict.version, reference
        ));
    }
    (verdict.source_hash != hash).then(|| {
        format!(
            "the verdict was captured on other source text (h={}, now h={hash}); {rerun}",
            verdict.source_hash
        )
    })
}

/// How a Java fixture's diagnostics compare with its recorded verdict
/// (REQ-9424). Every embedded file javac compiled is analyzed.
fn verdict_agreement(
    writer: &GoldWriter,
    verdict: &Verdict,
    compilation: &[vlie_common::Diagnostic],
) -> Agreement {
    static KEYS: OnceLock<CompilerKeyMap> = OnceLock::new();
    let keys = KEYS.get_or_init(CompilerKeyMap::from_descriptors);
    let files = all_files(writer);
    let mut reported = Vec::new();
    for (index, diags) in files.iter().enumerate() {
        reported.extend(diags.iter().map(|d| writer.locate(index, d)));
    }
    // A diagnostic of the compilation lies in no file, as javac's lies on
    // line 0.
    reported.extend(compilation.iter().map(|d| LocatedDiagnostic {
        code: d.code(),
        severity: d.kind.default_severity(),
        start_line: 0,
        javac_line: 0,
    }));
    compare_with_verdict(verdict, &reported, keys, |diagnostic, codes| {
        writer.withholding_requirement(diagnostic, codes, &files)
    })
}

/// Check one diagnostics fixture: its gold, its ranges and its header.
fn check_diagnostics_fixture(fixture: &Path) -> Result<(), Failed> {
    let (whole, decoded, language) = load(fixture)?;
    let (source, stated_edits) = split_edits(&decoded.text)?;
    let source = source.to_string();
    let mut writer = GoldWriter::try_new(&source, file_name(fixture)?, language)
        .map_err(|e| Failed::from(e.to_string()))?;
    if let Some(undecodable) = decoded.undecodable {
        if !stated_edits.is_empty() {
            return Err(Failed::from(
                "a fixture with bytes its encoding can't map states no edit, whose text has no bytes",
            ));
        }
        writer.set_undecodable(undecodable).map_err(Failed::from)?;
    }
    let diags = vlie_analysis::all_diagnostics(writer.test_db().db(), writer.primary_file());

    let mut problems = Vec::new();
    for diag in diags.iter() {
        if !writer.starts_on_significant_token(diag) {
            problems.push(format!(
                "{} at {} starts on whitespace or a comment",
                diag.code(),
                writer.start_of(diag)
            ));
        }
    }
    let mut expected = parse_annotations(&source).map_err(|e| Failed::from(e.to_string()))?;
    expected.extend(writer.header().at.iter().cloned());
    // Only the last file of a multi-file fixture is analyzed, so a caret in
    // an earlier one could never be met; name it rather than report it as
    // a diagnostic Vlie missed.
    let primary_start = writer.files().last().map_or(0, |f| f.first_line);
    for e in expected.iter().filter(|e| e.line <= primary_start) {
        problems.push(format!(
            "{}@{} is in a file before the last one, which alone is analyzed; \
             move that file to the end of the fixture",
            e.code, e.line
        ));
    }
    let expect_none = writer.header().expect_none;
    let compilation = compilation_diagnostics(&writer);
    let mut compilation_codes: Vec<&str> = compilation.iter().map(|d| d.code()).collect();
    compilation_codes.sort();
    if compilation_codes != writer.header().compilation {
        problems.push(format!(
            "the compilation reports {compilation_codes:?}, and the fixture's `//! compilation:` states {:?}",
            writer.header().compilation
        ));
    }
    let stated_compilation = !writer.header().compilation.is_empty();
    if expect_none && (!expected.is_empty() || stated_compilation) {
        problems.push("`//! expect: none` can't be combined with expected diagnostics".into());
    } else if !expect_none && expected.is_empty() && stated_compilation {
        // The compilation's diagnostics are the fixture's expectation, and
        // its files report nothing.
        if let Some(diag) = diags.first() {
            problems.push(format!(
                "{}@{} is reported but not stated",
                diag.code(),
                writer.start_of(diag)
            ));
        }
    } else if !expect_none && expected.is_empty() {
        problems.push(
            "the fixture states no expectation: annotate each diagnostic it expects beside its \
             line, or start it with `//! expect: none`"
                .into(),
        );
    } else {
        let reported: Vec<_> = diags
            .iter()
            .map(|diag| (diag.code().to_string(), writer.start_of(diag)))
            .collect();
        let mismatch = match_expectations(&expected, &reported);
        if !mismatch.is_empty() {
            problems.push(expectation_mismatch(&mismatch));
        }
    }

    let mut withheld = Vec::new();
    if carries_javac_verdict(writer.files(), writer.header().kotlin_module_name.is_some()) {
        // A stale verdict says nothing about this text, so it is not compared.
        if let Some(stale) = stale_verdict(fixture, &whole, &writer) {
            problems.push(stale);
        } else if let Some(verdict) = &writer.header().verdict {
            let agreement = verdict_agreement(&writer, verdict, &compilation);
            withheld = agreement.withheld;
            if !agreement.disagreements.is_empty() {
                problems.push(format!(
                    "diagnostics disagree with the recorded javac verdict (to capture it again, \
                     run `cargo xtask verdict {}`):\n    {}",
                    trial_name(fixture),
                    agreement.disagreements.join("\n    ")
                ));
            }
        }
    }

    let mut output = writer.source_section();
    output.push_str(&writer.format_diagnostics("Diagnostics", &diags));
    if !compilation.is_empty() {
        output.push_str("\n## Compilation diagnostics\n");
        for diagnostic in &compilation {
            output.push_str(&format!("{} {}\n", diagnostic.code(), diagnostic.message()));
        }
    }
    if !withheld.is_empty() {
        output.push_str("\n## Withheld from the javac verdict\n");
        for error in &withheld {
            output.push_str(&format!("  {error}\n"));
        }
    }
    for edit in &stated_edits {
        let target = edit_target(&writer, edit)?;
        writer.set_file_text(target, &edit.text);
        let after = vlie_analysis::all_diagnostics(writer.test_db().db(), writer.primary_file());
        let file = edit.file.as_deref().unwrap_or("the analyzed file");
        output.push_str(&format!("\n## After edit of {file}\n{}", edit.text));
        output.push_str(&writer.format_diagnostics("Diagnostics after edit", &after));
    }
    vlie_gold::layer::finish_gold_check(problems, || {
        vlie_gold::layer::assert_sidecar(&sidecar(fixture, ".gold"), &output);
    })
}

/// Names each stated diagnostic Vlie didn't report and each reported one the
/// fixture doesn't state.
fn expectation_mismatch(mismatch: &Mismatch) -> String {
    let mut message = String::from("diagnostics differ from the fixture's expectations");
    if !mismatch.missing.is_empty() {
        let missing: Vec<String> = mismatch.missing.iter().map(ToString::to_string).collect();
        message.push_str(&format!(
            "\n  stated but not reported: {}",
            missing.join(", ")
        ));
    }
    if !mismatch.unstated.is_empty() {
        let unstated: Vec<String> = mismatch
            .unstated
            .iter()
            .map(|(code, start)| format!("{code}@{start}"))
            .collect();
        message.push_str(&format!(
            "\n  reported but not stated: {}",
            unstated.join(", ")
        ));
    }
    message
}

/// The fixture's compilation-level diagnostics (ADR-0545): the ones its
/// options decide, and `-Werror`'s over every file's findings, each at the
/// level its code gives it.
fn compilation_diagnostics(writer: &GoldWriter) -> Vec<vlie_common::Diagnostic> {
    let db = writer.test_db().db();
    let mut out: Vec<vlie_common::Diagnostic> = vlie_analysis::compilation_diagnostics(db)
        .iter()
        .chain(vlie_analysis::class_file_diagnostics(db).iter())
        .map(|c| c.diagnostic.clone())
        .collect();
    if let Some(options) = db.compiler_options() {
        let findings = all_files(writer)
            .into_iter()
            .flatten()
            .map(|d| (d.kind, d.kind.default_severity()));
        out.extend(vlie_analysis::werror_diagnostic(
            options.default(db),
            findings,
        ));
    }
    out
}

/// Every embedded file's diagnostics, in file order.
fn all_files(writer: &GoldWriter) -> Vec<Vec<vlie_common::Diagnostic>> {
    (0..writer.files().len())
        .map(|i| {
            vlie_analysis::all_diagnostics(writer.test_db().db(), writer.source_file(i)).to_vec()
        })
        .collect()
}

/// Edits one fixture in the database it was analyzed in, and requires each
/// result to equal a fresh database's analysis of the edited text, and the
/// revert to give back the first analysis (REQ-9444).
///
/// The edits are each stated edit, a line inserted at the top of the analyzed
/// file, which moves every position after it, and in a multi-file fixture a
/// line inserted at the top of the first file, which the analyzed file reads.
fn check_edits(fixture: &Path) -> Result<(), Failed> {
    let (_, decoded, language) = load(fixture)?;
    let (source, stated_edits) = split_edits(&decoded.text)?;
    let name = file_name(fixture)?;
    // A fixture read from bytes its encoding can't map starts with their
    // record, which an edit's text, having no bytes, clears and a revert to
    // the text on disk gives back (REQ-8271).
    let undecodable = decoded.undecodable.clone();
    let reread = |writer: &mut GoldWriter| match &undecodable {
        Some(undecodable) => writer
            .set_undecodable(undecodable.clone())
            .map_err(Failed::from),
        None => Ok(()),
    };
    let open = |src: &str| {
        let mut writer =
            GoldWriter::try_new(src, name, language).map_err(|e| Failed::from(e.to_string()))?;
        reread(&mut writer)?;
        Ok::<_, Failed>(writer)
    };
    let mut warm = open(source)?;
    let original = all_files(&warm);

    let primary = warm.files().len() - 1;
    let mut edits: Vec<(usize, String)> = Vec::new();
    for edit in &stated_edits {
        edits.push((edit_target(&warm, edit)?, edit.text.clone()));
    }
    edits.push((primary, format!("\n{}", warm.files()[primary].content)));
    if primary > 0 {
        edits.push((0, format!("\n{}", warm.files()[0].content)));
    }

    for (index, text) in edits {
        let before = warm.files()[index].content.clone();
        warm.set_file_text(index, &text);
        let incremental = all_files(&warm);
        let mut fresh = open(source)?;
        fresh.set_file_text(index, &text);
        let expected = all_files(&fresh);
        if incremental != expected {
            return Err(Failed::from(format!(
                "after editing file {index}, the incremental diagnostics differ from a fresh analysis\n  incremental: {incremental:#?}\n  fresh: {expected:#?}"
            )));
        }
        warm.set_file_text(index, &before);
        reread(&mut warm)?;
        let reverted = all_files(&warm);
        if reverted != original {
            return Err(Failed::from(format!(
                "reverting the edit of file {index} didn't give back the first analysis\n  reverted: {reverted:#?}\n  first: {original:#?}"
            )));
        }
    }
    Ok(())
}

/// Check one pipeline fixture against its full-pipeline gold.
fn check_pipeline_fixture(fixture: &Path) -> Result<(), Failed> {
    let (_, decoded, language) = load(fixture)?;
    let writer = GoldWriter::try_new(&decoded.text, file_name(fixture)?, language)
        .map_err(|e| Failed::from(e.to_string()))?
        .lex_parse()
        .hir();
    let all = vlie_analysis::all_diagnostics(writer.test_db().db(), writer.primary_file());
    let output = writer
        .infer()
        .import_map()
        // `resolution`/`visible_names` render only for a fixture that declares a
        // `test` member (the resolve-suite convention); every other fixture adds
        // no section, so these are safe to run uniformly.
        .resolution()
        .visible_names()
        .with_diagnostics(all.iter().cloned())
        .finish();
    vlie_gold::layer::assert_sidecar(&sidecar(fixture, ".gold"), &output);
    // The tree holds valid programs, so an Error in a Java one is either an
    // invalid fixture or a false positive (REQ-9416). Kotlin fixtures join
    // with Kotlin conformance.
    if language == Language::Java {
        let errors: Vec<&str> = all
            .iter()
            .filter(|d| d.kind.default_severity() == Severity::Error)
            .map(|d| d.code())
            .collect();
        if !errors.is_empty() {
            return Err(Failed::from(format!(
                "a valid-program fixture received {}; make the fixture a program javac accepts, or move it to a layer tree",
                errors.join(", ")
            )));
        }
    }
    Ok(())
}

/// Which diagnostics fixtures get `edit::` incremental trials, controlled by
/// `VLIE_GOLD_EDITS` (`full`, `sample`, `stated`, `none`; defaults to `full`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
enum EditMode {
    /// Every diagnostics fixture gets an `edit::` trial (CI and default).
    Full,
    /// Every fixture with `// ===== after edit`, plus the first single-file and
    /// first multi-file fixture of every theme, plus every 10th fixture.
    Sample,
    /// Only fixtures declaring explicit `// ===== after edit` sections.
    Stated,
    /// Skip `edit::` trials.
    None,
}

fn edit_mode() -> EditMode {
    let Ok(raw) = std::env::var("VLIE_GOLD_EDITS") else {
        return EditMode::Full;
    };
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "full" => EditMode::Full,
        "sample" => EditMode::Sample,
        "stated" => EditMode::Stated,
        "none" => EditMode::None,
        other => panic!(
            "VLIE_GOLD_EDITS must be one of `full`, `sample`, `stated`, `none` (got {other:?})"
        ),
    }
}

/// Whether `fixture` at sorted index `idx` receives an `edit::` trial under
/// `mode`.
fn include_edit_trial(
    mode: EditMode,
    fixture: &Path,
    idx: usize,
    seen_single: &mut std::collections::BTreeSet<std::path::PathBuf>,
    seen_multi: &mut std::collections::BTreeSet<std::path::PathBuf>,
) -> bool {
    match mode {
        EditMode::Full => true,
        EditMode::None => false,
        EditMode::Stated => std::fs::read(fixture).ok().is_some_and(|b| {
            b.windows(AFTER_EDIT.len())
                .any(|w| w == AFTER_EDIT.as_bytes())
        }),
        EditMode::Sample => {
            if idx.is_multiple_of(10) {
                return true;
            }
            let bytes = std::fs::read(fixture).unwrap_or_default();
            if bytes
                .windows(AFTER_EDIT.len())
                .any(|w| w == AFTER_EDIT.as_bytes())
            {
                return true;
            }
            let theme = fixture.parent().unwrap_or(fixture).to_path_buf();
            let multi_marker = b"// ===== file:";
            let is_multi = bytes.windows(multi_marker.len()).any(|w| w == multi_marker);
            if is_multi {
                seen_multi.insert(theme)
            } else {
                seen_single.insert(theme)
            }
        }
    }
}

/// Optional deterministic sharding via `VLIE_GOLD_SHARD=i/N` (`1 <= i <= N`),
/// used by CI to run the gold suite across parallel runners while keeping
/// local runs unsharded.
fn gold_shard() -> Option<(usize, usize)> {
    let raw = std::env::var("VLIE_GOLD_SHARD").ok()?;
    let (index, total) = raw
        .split_once('/')
        .unwrap_or_else(|| panic!("VLIE_GOLD_SHARD must have the form `i/N` (got {raw:?})"));
    let index: usize = index
        .parse()
        .unwrap_or_else(|e| panic!("invalid VLIE_GOLD_SHARD index {index:?}: {e}"));
    let total: usize = total
        .parse()
        .unwrap_or_else(|e| panic!("invalid VLIE_GOLD_SHARD total {total:?}: {e}"));
    assert!(
        total >= 1 && (1..=total).contains(&index),
        "VLIE_GOLD_SHARD {raw:?} requires 1 <= index <= total"
    );
    Some((index, total))
}

fn main() {
    let args = Arguments::from_args();
    let mode = edit_mode();
    let mut seen_single = std::collections::BTreeSet::new();
    let mut seen_multi = std::collections::BTreeSet::new();
    let mut trials = Vec::new();
    for tree in [Tree::Diagnostics, Tree::Pipeline] {
        let root = workspace_root().join(tree.dir());
        let fixtures = collect_fixtures(&root);
        assert!(
            !fixtures.is_empty(),
            "no gold fixtures found under {root:?}"
        );
        for (idx, fixture) in fixtures.into_iter().enumerate() {
            if tree == Tree::Diagnostics
                && include_edit_trial(mode, &fixture, idx, &mut seen_single, &mut seen_multi)
            {
                let edited = fixture.clone();
                trials.push(fixture_trial(
                    format!("edit::{}", trial_name(&fixture)),
                    move || check_edits(&edited),
                ));
            }
            trials.push(fixture_trial(trial_name(&fixture), move || match tree {
                Tree::Diagnostics => check_diagnostics_fixture(&fixture),
                Tree::Pipeline => check_pipeline_fixture(&fixture),
            }));
        }
    }
    retain_listed(&mut trials);
    if let Some((shard, total)) = gold_shard() {
        trials = trials
            .into_iter()
            .enumerate()
            .filter(|(idx, _)| idx % total == shard - 1)
            .map(|(_, trial)| trial)
            .collect();
    }
    libtest_mimic::run(&args, trials).exit();
}
