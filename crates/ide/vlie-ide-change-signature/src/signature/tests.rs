// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for Java change signature: override family resolution, clash
//! checks, option parsing/validation, and provider integration.

mod callers;
mod defaults;
mod edge_cases;
mod imports;
mod names;
mod overloads;
mod own_calls;
mod rewrites;
mod safety;
mod thrown;
mod types;

use std::collections::BTreeMap;

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_diagnostics::Severity;
use vlie_gold::GoldWriter;
use vlie_salsa::{AvailabilityLevel, ClasspathInput, TestDb};

use super::options::{ParameterChange, SideEffectPolicy};
use super::*;
use crate::fixes::{FixData, FixProvider, compute_fix};
use crate::formatting::FormatOptions;
use crate::navigation::{symbol_at, symbol_view};
use crate::transaction::apply;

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

/// Applies `options` to the symbol at `needle` in file 0, verifies zero new
/// error diagnostics across every workspace file, and returns the
/// combined post-edit file texts.
pub(super) fn apply_and_verify(
    name: &str,
    source: &str,
    needle: &str,
    options: &ChangeSignatureOptions,
) -> Result<String, TransactionError> {
    let mut writer = workspace(name, source);
    let old_errors = collect_error_multiset(&writer);
    let tx = {
        let db = writer.test_db().db();
        let (file, sym) = find_symbol(&writer, needle);
        change_signature(db, file, sym, options, &FormatOptions::default())?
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

/// [`apply_and_verify`] for option texts.
pub(super) fn apply_answers(
    name: &str,
    source: &str,
    needle: &str,
    answers: Answers<'_>,
) -> Result<String, TransactionError> {
    let options = {
        let writer = workspace(name, source);
        let db = writer.test_db().db();
        let (file, symbol) = find_symbol(&writer, needle);
        let family = override_family(db, symbol_view(db, file), symbol)?;
        let current = read_current_signature(db, primary_member(&family, symbol).unwrap()).unwrap();
        let answers = answers
            .iter()
            .map(|(key, text)| (SmolStr::new(key), SmolStr::new(text)))
            .collect();
        ChangeSignatureOptions::from_answers(&current, &answers)?
    };
    apply_and_verify(name, source, needle, &options)
}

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
fn override_family_finds_declaration_and_two_overriders() {
    let src = "\
package p;
public interface Worker {
    int work(int a);
}
// file: p/First.java
package p;
public class First implements Worker {
    @Override
    public int work(int a) { return a + 1; }
}
// file: p/Second.java
package p;
public class Second extends First {
    @Override
    public int work(int a) { return a + 2; }
}";
    let writer = workspace("p/Worker.java", src);
    let db = writer.test_db().db();
    let (file, sym) = find_symbol(&writer, "work(int a)");
    let family = override_family(db, symbol_view(db, file), sym).expect("workspace family");
    assert_eq!(family.len(), 3);
    assert_eq!(family.iter().filter(|m| m.is_root).count(), 1);
    assert!(family.iter().any(|m| m.is_root && m.is_interface_member));
}

#[test]
fn override_family_refuses_library_overridden_method() {
    let dir = tempfile::tempdir().unwrap();
    let jar =
        vlie_service_tests::library_jar::library_jar(dir.path(), "lib/Api", &[("work", "(I)V")]);
    let src = "package p;\nclass Box extends lib.Api {\n    public void work(int a) {}\n}\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("p/Box.java", src, Language::Java);
    db.seal_workspace();
    let cp = ClasspathInput::new(db.db(), vec![jar].into());
    db.db_mut().set_classpath(cp);
    let offset = TextSize::try_from(src.find("work(int a)").unwrap()).unwrap();
    let sym = symbol_at(db.db(), file, offset).unwrap();
    let err = override_family(db.db(), symbol_view(db.db(), file), sym).unwrap_err();
    assert_eq!(err, Refusal::LibraryMember);
}

#[test]
fn override_family_refuses_library_supertype_and_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let jar = vlie_service_tests::library_jar::library_jar(
        dir.path(),
        "lib/Runner",
        &[("execute", "(I)I")],
    );
    let src = "\
package p;
public class Impl extends lib.Runner {
    public int execute(int a) { return a; }
}
";
    let mut db = TestDb::new();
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
fn signature_clash_refuses_existing_overload_and_erasure_clash() {
    let src = "\
package p;
class Holder<T> {}
class A {}
class B {}
class Box {
    void take(int a) {}
    void take(int a, A b) {}
    void take(Holder<A> items) {}
}";
    let opts_overload = ChangeSignatureOptions {
        parameters: Some(vec![
            ParameterChange::Existing {
                old_index: 0,
                new_type: None,
                new_name: None,
                is_vararg: None,
            },
            ParameterChange::Added {
                ty: "A".into(),
                name: "label".into(),
                default_value: "new A()".into(),
                is_vararg: false,
            },
        ]),
        ..Default::default()
    };
    assert_eq!(
        apply_and_verify("p/Box.java", src, "take(int a)", &opts_overload),
        Err(TransactionError::Refused(Refusal::SignatureTaken))
    );

    let opts_erasure = ChangeSignatureOptions {
        parameters: Some(vec![ParameterChange::Existing {
            old_index: 0,
            new_type: Some("Holder<B>".into()),
            new_name: None,
            is_vararg: None,
        }]),
        ..Default::default()
    };
    assert_eq!(
        apply_and_verify("p/Box.java", src, "take(int a)", &opts_erasure),
        Err(TransactionError::Refused(Refusal::SignatureTaken))
    );
}

#[test]
fn signature_clash_refuses_supertype_and_subtype_clash() {
    let src = "\
class Base {
    void first(int a) {}
    void second(int a) {}
}
// file: Sub.java
class Sub extends Base {
    void second(long a) {}
}";
    let opts = ChangeSignatureOptions {
        name: Some("second".into()),
        ..Default::default()
    };
    assert_eq!(
        apply_and_verify("Base.java", src, "first(int a)", &opts),
        Err(TransactionError::Refused(Refusal::SignatureTaken))
    );

    let opts_sub = ChangeSignatureOptions {
        name: Some("second".into()),
        parameters: Some(vec![ParameterChange::Existing {
            old_index: 0,
            new_type: Some("long".into()),
            new_name: None,
            is_vararg: None,
        }]),
        ..Default::default()
    };
    assert_eq!(
        apply_and_verify("Base.java", src, "first(int a)", &opts_sub),
        Err(TransactionError::Refused(Refusal::WouldOverride))
    );
}

#[test]
fn signature_clash_refuses_illegal_access_and_duplicate_delegating_erasure() {
    let src = "\
interface Api {
    void work(int a);
}
class Impl implements Api {
    @Override
    public void work(int a) {}
}";
    let bad_access = ChangeSignatureOptions {
        access: Some(AccessModifier::Protected),
        ..Default::default()
    };
    assert_eq!(
        apply_and_verify("Api.java", src, "work(int a)", &bad_access),
        Err(TransactionError::Refused(Refusal::InvalidAccess))
    );

    let same_erasure_delegate = ChangeSignatureOptions {
        parameters: Some(vec![ParameterChange::Existing {
            old_index: 0,
            new_type: None,
            new_name: Some("count".into()),
            is_vararg: None,
        }]),
        keep_delegating_overload: true,
        ..Default::default()
    };
    assert_eq!(
        apply_and_verify("Api.java", src, "work(int a)", &same_erasure_delegate),
        Err(TransactionError::Refused(Refusal::SignatureTaken))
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
    let data = FixData::ChangeSignature {
        target: target.clone(),
        options: answers,
    };
    let tx = compute_fix(db, file, &data, &FormatOptions::default()).unwrap();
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
        let bad_data = FixData::ChangeSignature {
            target: target.clone(),
            options: bad,
        };
        let err = compute_fix(db, file, &bad_data, &FormatOptions::default()).unwrap_err();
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
        let bad_data = FixData::ChangeSignature {
            target: target.clone(),
            options: bad,
        };
        let err = compute_fix(db, file, &bad_data, &FormatOptions::default()).unwrap_err();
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
    let empty_data = FixData::ChangeSignature {
        target,
        options: BTreeMap::new(),
    };
    assert_eq!(
        compute_fix(db, file, &empty_data, &FormatOptions::default()),
        Err(TransactionError::Refused(Refusal::NoChange))
    );
}

#[test]
fn provider_offers_on_declaration_and_call_and_computes_from_option_map() {
    let src = "\
class Box {
    int compute(int a) { return a; }
    int use() { return compute(4); }
}";
    let writer = workspace("Box.java", src);
    let db = writer.test_db().db();
    let file = writer.source_file(0);

    let decl_off = TextSize::try_from(file.content(db).find("compute(int a)").unwrap()).unwrap();
    let decl_offers = ChangeSignature.offer_range(db, file, TextRange::empty(decl_off));
    assert_eq!(decl_offers.len(), 1);
    assert_eq!(decl_offers[0].0, "Change signature of 'compute'");

    let call_off = TextSize::try_from(file.content(db).find("compute(4)").unwrap()).unwrap();
    let call_offers = ChangeSignature.offer_range(db, file, TextRange::empty(call_off));
    assert_eq!(call_offers.len(), 1);
    assert_eq!(call_offers[0].0, "Change signature of 'compute'");

    let sym = symbol_at(db, file, decl_off).unwrap();
    let specs = option_specs(db, file, sym);
    assert_eq!(specs.len(), 7);
    assert_eq!(specs[0].key, OPT_NAME);
    assert_eq!(specs[0].default, "compute");

    let FixData::ChangeSignature { target, .. } = &call_offers[0].1 else {
        panic!("expected ChangeSignature data");
    };
    let mut answers = BTreeMap::new();
    answers.insert(SmolStr::new_static(OPT_NAME), SmolStr::new_static("run"));
    answers.insert(
        SmolStr::new_static(OPT_PARAMETERS),
        SmolStr::new_static("#0 :x, int bonus = 1"),
    );
    let data = FixData::ChangeSignature {
        target: target.clone(),
        options: answers,
    };
    let tx = compute_fix(db, file, &data, &FormatOptions::default()).expect("computed edit");
    let edited = apply(file.content(db), &tx.file_edits[0].edits);
    assert!(
        edited.contains("int run(int x, int bonus) { return x; }"),
        "{edited}"
    );
    assert!(edited.contains("return run(4, 1);"), "{edited}");
}

#[test]
fn registry_declares_options_and_compute_with_options_merges_cli_pairs() {
    use crate::fixes::{FixRegistry, OptionKind, compute_fix_with_options};

    let src = "\
class Calc {
    public Calc(int seed) {}
    protected int add(int a, int b) { return a + b; }
    int use() { return add(1, 2); }
}";
    let writer = workspace("Calc.java", src);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let registry = FixRegistry::default();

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

    // `compute_fix_with_options` merges CLI `key=value` pairs into answers.
    let tx = compute_fix_with_options(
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
    let unknown_err = compute_fix_with_options(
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

    let bad_params_err = compute_fix_with_options(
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
    let bad_ret_err = compute_fix_with_options(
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

    let bad_throws_err = compute_fix_with_options(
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
