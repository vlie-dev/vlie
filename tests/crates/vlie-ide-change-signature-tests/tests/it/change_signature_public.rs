// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whole workspace Change Signature contracts through the public provider.

mod callers;
mod defaults;
mod edge_cases;
mod imports;
mod names;
mod overloads;
mod own_calls;
mod thrown;
mod types;

use std::collections::BTreeMap;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::Severity;
use vlie_formatter::FormatOptions;
use vlie_gold::GoldWriter;
use vlie_hir_queries::DefKind;
use vlie_ide_change_signature::refactor_signature::*;
use vlie_ide_code_actions::code_actions::CodeActionRegistry;
use vlie_ide_edit::code_action_api::{
    CodeActionData, CodeActionProvider, OptionKind, Refusal, compute_refactoring_with_options,
};
use vlie_ide_edit::transaction::{RefactoringTransaction, TransactionError, apply};
use vlie_ide_symbol_queries::navigation::symbol_at;
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_salsa::{AvailabilityLevel, ClasspathInput, SourceFile, TestDb, VlieDatabase};

const PROVIDERS: &[&dyn CodeActionProvider] = &[&ChangeSignature];

fn compute_code_action(
    db: &VlieDatabase,
    file: SourceFile,
    data: &CodeActionData,
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    compute_code_action_with_options(db, file, data, options, &[])
}

fn compute_code_action_with_options(
    db: &VlieDatabase,
    file: SourceFile,
    data: &CodeActionData,
    options: &FormatOptions,
    refactor_options: &[(String, String)],
) -> Result<RefactoringTransaction, TransactionError> {
    compute_refactoring_with_options(PROVIDERS, db, file, data, options, refactor_options)
}

pub(super) fn workspace(name: &str, source: &str) -> GoldWriter {
    let source = source.replace("// file: ", "// ===== file: ");
    let lines: Vec<String> = source
        .split('\n')
        .map(|line| {
            if line.starts_with("// ===== file: ") {
                format!("{line} =====")
            } else {
                line.to_owned()
            }
        })
        .collect();
    let wrapped = format!("// ===== file: {name} =====\n{}", lines.join("\n"));
    let language = Language::from_extension(name.rsplit('.').next().unwrap());
    GoldWriter::new(&wrapped, name, language)
}

pub(super) fn find_symbol<'db>(
    writer: &'db GoldWriter,
    needle: &str,
) -> (SourceFile, DefKind<'db>) {
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let offset = file
        .content(db)
        .find(needle)
        .unwrap_or_else(|| panic!("missing `{needle}` in {}", file.content(db)));
    let sym = symbol_at(db, file, TextSize::try_from(offset).unwrap())
        .unwrap_or_else(|| panic!("no symbol at `{needle}`"));
    (file, sym)
}

/// Applies `answers` to the symbol at `needle` in file 0, verifies zero new
/// error diagnostics across every workspace file, and returns the
/// combined post-edit file texts.
pub(super) fn apply_answers(
    name: &str,
    source: &str,
    needle: &str,
    answers: Answers<'_>,
) -> Result<String, TransactionError> {
    let mut writer = workspace(name, source);
    let old_errors = collect_error_multiset(&writer);
    let tx = {
        let db = writer.test_db().db();
        let (file, sym) = find_symbol(&writer, needle);
        let target = SymbolId::of(db, &sym).unwrap();
        let answers = answers
            .iter()
            .map(|(key, text)| (SmolStr::new(key), SmolStr::new(text)))
            .collect();
        change_signature_with_answers(db, file, &target, &answers, &FormatOptions::default())?
    };
    let file_count = writer.files().len();
    for index in 0..file_count {
        let (fid, text) = {
            let db = writer.test_db().db();
            let sf = writer.source_file(index);
            (sf.file_id(db), sf.content(db).clone())
        };
        if let Some(fe) = tx.file_edits.iter().find(|e| e.file == fid) {
            writer.set_file_text(index, &apply(&text, &fe.edits));
        }
    }
    let new_errors = collect_error_multiset(&writer);
    let mut introduced = Vec::new();
    for (sig_key, &after_count) in &new_errors {
        let before_count = old_errors.get(sig_key).copied().unwrap_or(0);
        if after_count > before_count {
            introduced.push(format!("{sig_key} (+{})", after_count - before_count));
        }
    }
    assert!(
        introduced.is_empty(),
        "change_signature introduced errors!\nintroduced: {introduced:?}\nbefore: {old_errors:?}\nafter: {new_errors:?}\ntext:\n{}",
        render_workspace(&writer)
    );
    Ok(render_workspace(&writer))
}

/// The option texts of one change by their keys.
pub(super) type Answers<'a> = &'a [(&'a str, &'a str)];

/// Checks that `answers` leave every text of `expected` in the workspace.
pub(super) fn assert_changes(
    name: &str,
    source: &str,
    needle: &str,
    answers: Answers<'_>,
    expected: &[&str],
) {
    let text = apply_answers(name, source, needle, answers)
        .unwrap_or_else(|error| panic!("{answers:?} on {source}: {error}"));
    for part in expected {
        assert!(
            text.contains(part),
            "missing `{part}` after {answers:?}:\n{text}"
        );
    }
}

/// Checks that `answers` are refused with a message that has `reason`.
pub(super) fn assert_refuses(
    name: &str,
    source: &str,
    needle: &str,
    answers: Answers<'_>,
    reason: &str,
) {
    match apply_answers(name, source, needle, answers) {
        Err(error @ TransactionError::Refused(_)) => {
            assert!(error.to_string().contains(reason), "{answers:?}: {error}");
        }
        other => panic!("{answers:?} on {source}: {other:?}"),
    }
}

fn collect_error_multiset(writer: &GoldWriter) -> BTreeMap<String, usize> {
    let db = writer.test_db().db();
    let mut out: BTreeMap<String, usize> = BTreeMap::new();
    for i in 0..writer.files().len() {
        let file = writer.source_file(i);
        let report =
            vlie_analysis::compute_file_diagnostics(db, file, AvailabilityLevel::FullSemantic);
        for d in report.diagnostics.iter() {
            let base = vlie_salsa::diagnostic_level(db, file.file_id(db), d.kind);
            let origin = vlie_salsa::source_origin(db, file.file_id(db));
            if origin.unconfigured_level(d.kind, base) == Some(Severity::Error) {
                let key = format!("{}:{} {:?}", file.path(db), d.code(), d.args);
                *out.entry(key).or_insert(0) += 1;
            }
        }
    }
    out
}

fn render_workspace(writer: &GoldWriter) -> String {
    let db = writer.test_db().db();
    let mut files = Vec::new();
    for i in 0..writer.files().len() {
        let sf = writer.source_file(i);
        let text = sf.content(db).trim_end().to_owned();
        if i == 0 {
            files.push(text);
        } else {
            files.push(format!("// file: {}\n{text}", sf.path(db)));
        }
    }
    files.join("\n")
}

#[test]
fn override_family_refuses_library_supertype_and_changes_nothing() {
    let archives = std::sync::Arc::new(vlie_test_mocks::MemoryArchiveReader::new());
    let jar =
        archives.insert_abstract_class("/memory/runner.jar", "lib/Runner", &[("execute", "(I)I")]);
    let src = "\
package p;
public class Impl extends lib.Runner {
    public int execute(int a) { return a; }
}
";
    let mut db = TestDb::new();
    db.db_mut().set_archive_reader(archives);
    let (file, _) = db.add_file_at("p/Impl.java", src, Language::Java);
    db.seal_workspace();
    let cp = ClasspathInput::new(db.db(), vec![jar].into());
    db.db_mut().set_classpath(cp);
    let offset = TextSize::try_from(src.find("execute(int a)").unwrap()).unwrap();
    let sym = symbol_at(db.db(), file, offset).unwrap();
    let opts = ChangeSignatureOptions {
        name: Some("runNow".into()),
        ..Default::default()
    };
    assert_eq!(
        change_signature(db.db(), file, sym, &opts, &FormatOptions::default()),
        Err(TransactionError::Refused(Refusal::LibraryMember))
    );
}

#[test]
fn options_parse_generic_commas_and_reject_malformed_answers() {
    let src = "\
class Pair<A, B> {}
class Box {
    void f(int a, int b) {}
}";
    let writer = workspace("Box.java", src);
    let db = writer.test_db().db();
    let (file, sym) = find_symbol(&writer, "f(int a");
    let target = SymbolId::of(db, &sym).unwrap();

    // Generic type with comma in parameter list parses cleanly.
    let mut answers = BTreeMap::new();
    answers.insert(
        SmolStr::new_static(OPT_PARAMETERS),
        SmolStr::new_static("#1, #0 Pair<Box, Box> pair"),
    );
    let data = CodeActionData::ChangeSignature {
        target: target.clone(),
        options: answers,
    };
    let tx = compute_code_action(db, file, &data, &FormatOptions::default()).unwrap();
    let edited = apply(file.content(db), &tx.file_edits[0].edits);
    assert!(
        edited.contains("void f(int b, Pair<Box, Box> pair)"),
        "{edited}"
    );

    // Invalid option answers are refused before any edit.
    for (key, value) in [
        (OPT_NAME, "class"),
        (OPT_PARAMETERS, "#0, #0"),
        (OPT_PARAMETERS, "#9"),
        (OPT_PARAMETERS, "int... rest = 0, int tail = 1"),
        (OPT_PARAMETERS, "int added = 1 +"),
    ] {
        let mut bad = BTreeMap::new();
        bad.insert(SmolStr::new(key), SmolStr::new(value));
        let bad_data = CodeActionData::ChangeSignature {
            target: target.clone(),
            options: bad,
        };
        let err = compute_code_action(db, file, &bad_data, &FormatOptions::default()).unwrap_err();
        assert!(
            matches!(err, TransactionError::Refused(Refusal::InvalidOption(_))),
            "expected Refusal::InvalidOption for {key}={value}, got {err:?}"
        );
        if key == OPT_PARAMETERS {
            assert!(
                err.to_string().contains(OPT_PARAMETERS),
                "malformed parameters error must name `parameters`: {err}"
            );
        }
    }
    for (key, value) in [(OPT_ACCESS, "internal"), ("unknown_key", "1")] {
        let mut bad = BTreeMap::new();
        bad.insert(SmolStr::new(key), SmolStr::new(value));
        let bad_data = CodeActionData::ChangeSignature {
            target: target.clone(),
            options: bad,
        };
        let err = compute_code_action(db, file, &bad_data, &FormatOptions::default()).unwrap_err();
        assert!(
            matches!(err, TransactionError::InvalidOption { key: ref err_key, .. } if err_key == key),
            "expected InvalidOption for {key}={value}, got {err:?}"
        );
        assert!(
            err.to_string().contains(key),
            "invalid option error must name `{key}`: {err}"
        );
    }

    // Empty options produce `Refusal::NoChange`.
    let empty_data = CodeActionData::ChangeSignature {
        target,
        options: BTreeMap::new(),
    };
    assert_eq!(
        compute_code_action(db, file, &empty_data, &FormatOptions::default()),
        Err(TransactionError::Refused(Refusal::NoChange))
    );
}

#[test]
fn registry_declares_options_and_compute_with_options_merges_cli_pairs() {
    let src = "\
class Calc {
    public Calc(int seed) {}
    protected int add(int a, int b) { return a + b; }
    int use() { return add(1, 2); }
}";
    let writer = workspace("Calc.java", src);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let registry = CodeActionRegistry::new(PROVIDERS);

    // Method declares all 7 options with current defaults.
    let method_off = TextSize::try_from(file.content(db).find("add(int a").unwrap()).unwrap();
    let method_offers = ChangeSignature.offer_range(db, file, TextRange::empty(method_off));
    let method_data = &method_offers[0].1;
    assert!(registry.requires_input_prompt(db, file, method_data));
    let method_opts = registry.options(db, file, method_data);
    let keys: Vec<&str> = method_opts.iter().map(|o| o.key.as_str()).collect();
    assert_eq!(
        keys,
        vec![
            OPT_NAME,
            OPT_RETURN_TYPE,
            OPT_ACCESS,
            OPT_PARAMETERS,
            OPT_THROWS,
            OPT_KEEP_DELEGATING_OVERLOAD,
            OPT_KEEP_SIDE_EFFECTS,
        ]
    );
    assert_eq!(method_opts[0].default.as_deref(), Some("add"));
    assert_eq!(method_opts[1].default.as_deref(), Some("int"));
    assert_eq!(method_opts[2].default.as_deref(), Some("protected"));
    assert!(matches!(method_opts[2].kind, OptionKind::Choice(_)));
    assert_eq!(
        method_opts[3].default.as_deref(),
        Some("#0 int a, #1 int b")
    );
    assert_eq!(method_opts[4].default.as_deref(), Some(""));
    assert_eq!(method_opts[5].default.as_deref(), Some("false"));
    assert_eq!(method_opts[6].default.as_deref(), Some("true"));

    // Constructor omits `name` and `return_type`.
    let ctor_off = TextSize::try_from(file.content(db).find("Calc(int seed)").unwrap()).unwrap();
    let ctor_offers = ChangeSignature.offer_range(db, file, TextRange::empty(ctor_off));
    let ctor_opts = registry.options(db, file, &ctor_offers[0].1);
    let ctor_keys: Vec<&str> = ctor_opts.iter().map(|o| o.key.as_str()).collect();
    assert_eq!(
        ctor_keys,
        vec![
            OPT_ACCESS,
            OPT_PARAMETERS,
            OPT_THROWS,
            OPT_KEEP_DELEGATING_OVERLOAD,
            OPT_KEEP_SIDE_EFFECTS,
        ]
    );

    // `compute_code_action_with_options` merges CLI `key=value` pairs into answers.
    let tx = compute_code_action_with_options(
        db,
        file,
        method_data,
        &FormatOptions::default(),
        &[
            ("name".to_owned(), "sum".to_owned()),
            (
                "parameters".to_owned(),
                "#1 int b, #0 int a, int bonus = 10".to_owned(),
            ),
        ],
    )
    .expect("computed edit with options");
    let edited = apply(file.content(db), &tx.file_edits[0].edits);
    assert!(
        edited.contains("protected int sum(int b, int a, int bonus) { return a + b; }"),
        "{edited}"
    );
    assert!(edited.contains("return sum(2, 1, 10);"), "{edited}");

    // Unknown option and malformed `parameters` are refused with messages naming them.
    let unknown_err = compute_code_action_with_options(
        db,
        file,
        method_data,
        &FormatOptions::default(),
        &[("bogus".to_owned(), "1".to_owned())],
    )
    .unwrap_err();
    assert!(
        unknown_err.to_string().contains("bogus"),
        "expected unknown option name in error: {unknown_err}"
    );

    let bad_params_err = compute_code_action_with_options(
        db,
        file,
        method_data,
        &FormatOptions::default(),
        &[("parameters".to_owned(), "not_a_param".to_owned())],
    )
    .unwrap_err();
    assert!(
        bad_params_err.to_string().contains("parameters"),
        "expected `parameters` in error: {bad_params_err}"
    );
    assert!(
        bad_params_err.to_string().contains("not_a_param"),
        "expected malformed value in error: {bad_params_err}"
    );

    // Unresolved `return_type` and `throws` types name both the option key and type text.
    let bad_ret_err = compute_code_action_with_options(
        db,
        file,
        method_data,
        &FormatOptions::default(),
        &[("return_type".to_owned(), "Missing".to_owned())],
    )
    .unwrap_err();
    assert!(
        bad_ret_err.to_string().contains("return_type")
            && bad_ret_err.to_string().contains("Missing"),
        "expected `return_type` and `Missing` in error: {bad_ret_err}"
    );

    let bad_throws_err = compute_code_action_with_options(
        db,
        file,
        method_data,
        &FormatOptions::default(),
        &[("throws".to_owned(), "Missing".to_owned())],
    )
    .unwrap_err();
    assert!(
        bad_throws_err.to_string().contains("throws")
            && bad_throws_err.to_string().contains("Missing"),
        "expected `throws` and `Missing` in error: {bad_throws_err}"
    );
}

#[test]
fn provider_does_not_offer_on_java_call_to_kotlin_function() {
    let src = "\
class A {
    int run(K k) { return k.foo(1); }
}
// file: K.kt
open class K {
    fun foo(a: Int): Int = a
}";
    let writer = workspace("A.java", src);
    let db = writer.test_db().db();
    let file = writer.source_file(0);

    let call_off = TextSize::try_from(file.content(db).find("foo(1)").unwrap()).unwrap();
    let offers = ChangeSignature.offer_range(db, file, TextRange::empty(call_off));
    assert!(
        offers.is_empty(),
        "change-signature must not be offered on a Java call to a Kotlin function: {offers:?}"
    );
}

mod typed_contract;
