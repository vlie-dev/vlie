// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Typed Change Signature options and family contracts.

use super::*;
use vlie_ide_change_signature::refactor_signature::family::override_family;
use vlie_ide_change_signature::refactor_signature::options::{
    AccessModifier, ParameterChange, SideEffectPolicy,
};
use vlie_ide_symbol_queries::navigation::symbol_view;

mod edge_cases;
mod rewrites;
mod safety;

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
    let archives = std::sync::Arc::new(vlie_test_mocks::MemoryArchiveReader::new());
    let jar = archives.insert_abstract_class("/memory/api.jar", "lib/Api", &[("work", "(I)V")]);
    let src = "package p;\nclass Box extends lib.Api {\n    public void work(int a) {}\n}\n";
    let mut db = TestDb::new();
    db.db_mut().set_archive_reader(archives);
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

    let CodeActionData::ChangeSignature { target, .. } = &call_offers[0].1 else {
        panic!("expected ChangeSignature data");
    };
    let mut answers = BTreeMap::new();
    answers.insert(SmolStr::new_static(OPT_NAME), SmolStr::new_static("run"));
    answers.insert(
        SmolStr::new_static(OPT_PARAMETERS),
        SmolStr::new_static("#0 :x, int bonus = 1"),
    );
    let data = CodeActionData::ChangeSignature {
        target: target.clone(),
        options: answers,
    };
    let tx =
        compute_code_action(db, file, &data, &FormatOptions::default()).expect("computed edit");
    let edited = apply(file.content(db), &tx.file_edits[0].edits);
    assert!(
        edited.contains("int run(int x, int bonus) { return x; }"),
        "{edited}"
    );
    assert!(edited.contains("return run(4, 1);"), "{edited}");
}
