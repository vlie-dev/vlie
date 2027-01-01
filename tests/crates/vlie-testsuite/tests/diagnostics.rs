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
//! - every file it embeds is Java and its `//! verdict:` is missing
//!   (REQ-9423);
//! - its `//! verdict:` was captured on other source text, or with a compiler
//!   other than the one `tests/oracle/reference.toml` pins for its release or
//!   language version (REQ-9425); the message names the `cargo xtask verdict`
//!   command that records it again;
//! - a Java fixture's diagnostics disagree with that verdict: in acceptance,
//!   in an error line, in the code on one, or in a recorded key no descriptor
//!   maps (REQ-9424, REQ-9428, `vlie_gold::compare_with_verdict`);
//! - kotlinc's recorded verdict accepts it and Vlie reports an Error
//!   (REQ-9424);
//! - a fixture with a reference verdict or an explicit type record is
//!   missing its compiler type sidecar, its record is stale, or it has a
//!   new or resolved type disagreement (REQ-9423);
//! - the control-flow stages disagree in a Java or Kotlin file, including the
//!   JLS completion projection for Java (REQ-4950, `reachability_agreement`).
//!
//! `UPDATE_EXPECT=1` rewrites only the `.gold` sidecar and never the fixture,
//! so the header a person wrote is never blessed by a regeneration, and a
//! fixture that contradicts it fails and keeps its gold (REQ-9405).
//!
//! Each fixture runs as its own [`libtest_mimic::Trial`] — a custom harness
//! (`harness = false` in `Cargo.toml`) — so one broken fixture reports its own
//! failure without hiding any other. Scope a run, or a regeneration, with a
//! substring filter on the test name, which is the fixture's path from the
//! workspace root:
//! `cargo test --workspace --test diagnostics -- 01-syntax`.

use vlie_test_support as _;

mod gold_trials;
mod reachability_agreement;

use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::sync::OnceLock;

use libtest_mimic::{Arguments, Failed};
use vlie_core::Language;
use vlie_diagnostics::{CompilerKeyMap, Severity};
use vlie_fixtures::{
    FixtureCompiler, ReferencePins, Verdict, carries_javac_verdict, fixture_source_hash,
};
use vlie_gold::annotations::{
    StatedEdit, check_fixture_expectations, parse_annotations, split_edits,
};
use vlie_gold::layer::{
    Selection, assert_sidecar, finish_check, finish_gold_check, fixture_language, sidecar,
    trial_name, workspace_root,
};
use vlie_gold::{
    Agreement, DecodedFixture, GoldWriter, LocatedDiagnostic, compare_with_verdict, decode_fixture,
    fixture_trial,
};

use gold_trials::{Check, EditMode, gold_trials};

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

/// The compiler versions `tests/oracle/reference.toml` pins verdicts to.
fn reference_pins() -> &'static ReferencePins {
    static PINS: OnceLock<ReferencePins> = OnceLock::new();
    PINS.get_or_init(|| ReferencePins::load(workspace_root()).unwrap_or_else(|e| panic!("{e:?}")))
}

/// Why a fixture's recorded verdict can't be trusted, if it can't: a Java
/// fixture records none (REQ-9423), or a recorded one was captured from other
/// source text or with another compiler than the reference for the fixture's
/// level (REQ-9425).
fn stale_verdict(fixture: &Path, whole: &[u8], writer: &GoldWriter) -> Option<String> {
    let header = writer.header();
    let java = carries_javac_verdict(writer.files(), header.kotlin_module_name.is_some());
    let compiler = if java {
        FixtureCompiler::Javac(header.release.or(header.source))
    } else {
        FixtureCompiler::kotlinc(
            header.kotlin_compiler.as_deref(),
            header.language_version,
            header.api_version,
        )
    };
    let rerun = format!("run `cargo xtask verdict {}`", trial_name(fixture));
    let Some(verdict) = &header.verdict else {
        return java.then(|| format!("the fixture records no javac verdict; {rerun}"));
    };
    reference_pins()
        .stale_verdict(compiler, verdict, whole)
        .map(|stale| format!("{stale}; {rerun}"))
}

/// How a Java fixture's diagnostics compare with its recorded verdict
/// (REQ-9424). Every embedded file javac compiled is analyzed.
fn verdict_agreement(
    writer: &GoldWriter,
    verdict: &Verdict,
    compilation: &[vlie_diagnostics::Diagnostic],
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

/// The Errors among a fixture's diagnostics, `diags` of the analyzed file and
/// `compilation`'s, when kotlinc accepts the fixture: it has none to answer
/// them (REQ-9424). kotlinc doesn't judge an analyzed Java file.
fn errors_kotlinc_accepts(
    writer: &GoldWriter,
    verdict: &Verdict,
    diags: &[vlie_diagnostics::Diagnostic],
    compilation: &[vlie_diagnostics::Diagnostic],
) -> Vec<String> {
    let judged = writer
        .files()
        .last()
        .is_some_and(|file| file.language.is_kotlin());
    if verdict.compiler != "kotlinc" || !verdict.accepts || !judged {
        return Vec::new();
    }
    // `kotlinc` only checks Kotlin sources; embedded `.java` files in a
    // cross-language `.kt` fixture are checked by javac and report `J*`
    // diagnostics that `kotlinc` does not emit.
    let is_error = |d: &&vlie_diagnostics::Diagnostic| {
        d.kind.default_severity() == Severity::Error && !d.code().starts_with('J')
    };
    let located = diags.iter().filter(is_error);
    located
        .map(|d| format!("{} at {}", d.code(), writer.start_of(d)))
        .chain(
            compilation
                .iter()
                .filter(is_error)
                .map(|d| d.code().to_string()),
        )
        .collect()
}

/// A diagnostics fixture in its database, before any stated edit.
struct DiagnosticsFixture<'a> {
    path: &'a Path,
    bytes: Vec<u8>,
    /// The fixture's text without its stated edits.
    source: String,
    edits: Vec<StatedEdit>,
    writer: GoldWriter,
}

/// What a diagnostics fixture shows before its stated edits.
struct Findings {
    problems: Vec<String>,
    /// The gold up to the stated edits.
    output: String,
}

/// Check one diagnostics fixture: its gold, its ranges, its header and the
/// agreement of its control-flow stages, with `reachability` the JLS
/// completion projection too.
fn check_diagnostics_fixture(path: &Path, reachability: bool) -> Result<(), Failed> {
    let mut fixture = DiagnosticsFixture::open(path)?;
    // The agreement check reads the database the diagnostics filled and runs
    // whatever became of them, so that a fixture that fails or panics here
    // still reports a disagreement. An edit would change what it reads.
    let findings = std::panic::catch_unwind(AssertUnwindSafe(|| fixture.findings()));
    let stages = reachability_agreement::stage_disagreement(&fixture.writer, reachability);
    finish_check(stages.into_iter().collect(), move || {
        let Findings {
            problems,
            mut output,
        } = findings.unwrap_or_else(|unwind| std::panic::resume_unwind(unwind))?;
        output.push_str(&fixture.apply_edits()?);
        finish_gold_check(problems, || {
            assert_sidecar(&sidecar(path, ".gold"), &output);
        })
    })
}

impl<'a> DiagnosticsFixture<'a> {
    fn open(path: &'a Path) -> Result<Self, Failed> {
        let (bytes, decoded, language) = load(path)?;
        let (source, edits) = split_edits(&decoded.text).map_err(Failed::from)?;
        let source = source.to_string();
        let mut writer = GoldWriter::try_new(&source, file_name(path)?, language)
            .map_err(|e| Failed::from(e.to_string()))?;
        if let Some(undecodable) = decoded.undecodable {
            if !edits.is_empty() {
                return Err(Failed::from(
                    "a fixture with bytes its encoding can't map states no edit, whose text has no bytes",
                ));
            }
            writer.set_undecodable(undecodable).map_err(Failed::from)?;
        }
        Ok(Self {
            path,
            bytes,
            source,
            edits,
            writer,
        })
    }

    /// Everything the fixture's own statements about its diagnostics are
    /// checked for, and its gold, before a stated edit.
    fn findings(&self) -> Result<Findings, Failed> {
        let Self {
            path: fixture,
            bytes: whole,
            source,
            writer,
            ..
        } = self;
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
        let mut expected = parse_annotations(source).map_err(|e| Failed::from(e.to_string()))?;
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
        let compilation = compilation_diagnostics(writer);
        let mut compilation_codes: Vec<&str> = compilation.iter().map(|d| d.code()).collect();
        compilation_codes.sort();
        if compilation_codes != writer.header().compilation {
            problems.push(format!(
                "the compilation reports {compilation_codes:?}, and the fixture's `//! compilation:` states {:?}",
                writer.header().compilation
            ));
        }
        let stated_compilation = !writer.header().compilation.is_empty();
        let reported: Vec<_> = diags
            .iter()
            .map(|diag| (diag.code().to_string(), writer.start_of(diag)))
            .collect();
        if let Some(problem) =
            check_fixture_expectations(expect_none, stated_compilation, &expected, &reported)
        {
            problems.push(problem);
        }

        let mut withheld = Vec::new();
        // A stale verdict says nothing about this text, so it is not compared.
        if let Some(stale) = stale_verdict(fixture, whole, writer) {
            problems.push(stale);
        } else if carries_javac_verdict(
            writer.files(),
            writer.header().kotlin_module_name.is_some(),
        ) && let Some(verdict) = &writer.header().verdict
        {
            let agreement = verdict_agreement(writer, verdict, &compilation);
            withheld = agreement.withheld;
            if !agreement.disagreements.is_empty() {
                problems.push(format!(
                    "diagnostics disagree with the recorded javac verdict (to capture it again, \
                     run `cargo xtask verdict {}`):\n    {}",
                    trial_name(fixture),
                    agreement.disagreements.join("\n    ")
                ));
            }
        } else if let Some(verdict) = &writer.header().verdict {
            let errors = errors_kotlinc_accepts(writer, verdict, &diags, &compilation);
            if !errors.is_empty() {
                problems.push(format!(
                    "the recorded kotlinc verdict accepts the fixture, and Vlie reports {}",
                    errors.join(", ")
                ));
            }
        }

        problems.extend(vlie_gold::type_records::check_fixture(
            fixture, whole, writer,
        ));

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
        Ok(Findings { problems, output })
    }

    /// Makes each stated edit in turn, and renders the diagnostics after it.
    fn apply_edits(&mut self) -> Result<String, Failed> {
        let mut output = String::new();
        for edit in &self.edits {
            let writer = &mut self.writer;
            let target = edit_target(writer, edit)?;
            writer.set_file_text(target, &edit.text);
            let after =
                vlie_analysis::all_diagnostics(writer.test_db().db(), writer.primary_file());
            let file = edit.file.as_deref().unwrap_or("the analyzed file");
            output.push_str(&format!("\n## After edit of {file}\n{}", edit.text));
            output.push_str(&writer.format_diagnostics("Diagnostics after edit", &after));
        }
        Ok(output)
    }
}

/// The fixture's compilation-level diagnostics (ADR-0545): the ones its
/// options decide, and `-Werror`'s over every file's findings, each at the
/// level its code gives it.
fn compilation_diagnostics(writer: &GoldWriter) -> Vec<vlie_diagnostics::Diagnostic> {
    let db = writer.test_db().db();
    let mut out: Vec<vlie_diagnostics::Diagnostic> = vlie_analysis::compilation_diagnostics(db)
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
fn all_files(writer: &GoldWriter) -> Vec<Vec<vlie_diagnostics::Diagnostic>> {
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
    let (source, stated_edits) = split_edits(&decoded.text).map_err(Failed::from)?;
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
    // The tree holds valid programs, so an Error in a Java one is either an
    // invalid fixture or a false positive (REQ-9416). Kotlin fixtures join
    // with Kotlin conformance.
    let mut problems = Vec::new();
    if language == Language::Java {
        let errors: Vec<&str> = all
            .iter()
            .filter(|d| d.kind.default_severity() == Severity::Error)
            .map(|d| d.code())
            .collect();
        if !errors.is_empty() {
            problems.push(format!(
                "a valid-program fixture received {}; make the fixture a program javac accepts, or move it to a layer tree",
                errors.join(", ")
            ));
        }
    }
    finish_gold_check(problems, || {
        assert_sidecar(&sidecar(fixture, ".gold"), &output);
    })
}

/// The harness fails a Kotlin verdict of another compiler than the pins give
/// for the fixture's language and API version, the default's included.
fn a_verdict_of_another_compiler_is_stale() -> Result<(), Failed> {
    let pins = reference_pins();
    for (header, older) in [
        ("", None),
        ("//! language-version: 2.0\n", Some("2.0")),
        ("//! language-version: 2.1\n", Some("2.1")),
        (
            "//! language-version: 2.3\n//! api-version: 2.0\n",
            Some("2.0"),
        ),
    ] {
        let source = format!("{header}class A\n");
        let level = older
            .map(str::parse)
            .transpose()
            .map_err(|e| Failed::from(format!("{e:?}")))?;
        let reference = pins.version_for(FixtureCompiler::Kotlinc(level));
        let hash = fixture_source_hash(source.as_bytes());
        for (version, stale) in [(reference, false), ("1.0.0", true)] {
            let text = format!("//! verdict: kotlinc {version} accept h={hash}\n{source}");
            let writer = GoldWriter::try_new(&text, "A.kt", Language::Kotlin)
                .map_err(|e| Failed::from(e.to_string()))?;
            let found = stale_verdict(Path::new("A.kt"), text.as_bytes(), &writer);
            if found.is_some() != stale {
                return Err(Failed::from(format!(
                    "a kotlinc {version} verdict with the header {header:?}: {found:?}"
                )));
            }
        }
    }
    Ok(())
}

/// Which fixtures get an `edit::` trial, by `VLIE_GOLD_EDITS` (`full`,
/// `sample`, `stated`, `none`; defaults to `full`).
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

fn main() {
    let args = Arguments::from_args();
    let harness = fixture_trial(
        "harness::a_verdict_of_another_compiler_is_stale".to_string(),
        a_verdict_of_another_compiler_is_stale,
    );
    let fixtures = gold_trials(edit_mode(), &Selection::from_env())
        .into_iter()
        .map(|trial| {
            let fixture = trial.fixture;
            fixture_trial(trial.name, move || match trial.check {
                Check::Diagnostics { reachability } => {
                    check_diagnostics_fixture(&fixture, reachability)
                }
                Check::Edits => check_edits(&fixture),
                Check::Pipeline => check_pipeline_fixture(&fixture),
            })
        });
    let trials = std::iter::once(harness).chain(fixtures).collect();
    libtest_mimic::run(&args, trials).exit();
}
