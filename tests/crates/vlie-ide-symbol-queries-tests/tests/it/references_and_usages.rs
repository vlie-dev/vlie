// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use parking_lot::Mutex;

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_hir_queries::DefKind;
use vlie_ide_symbol_queries::callables::call_member;
use vlie_ide_symbol_queries::navigation::file_bodies;
use vlie_ide_symbol_queries::references::{ReferenceKind, find_references};
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_ide_symbol_queries::symbol_at;
use vlie_ide_symbol_queries::usages::{archived, file_usages, usage_counts_for};
use vlie_test_mocks::TestDb;

fn at(text: &str, spelling: &str, occurrence: usize) -> TextSize {
    TextSize::of(&text[..text.match_indices(spelling).nth(occurrence).unwrap().0])
}

#[test]
fn confirmed_reference_cache_reuses_keys_and_agrees_with_usage_lists() {
    let logs = Arc::new(Mutex::new(None));
    let mut fixture = TestDb::with_logs(logs.clone());
    let declaration =
        "package p; public class Lib { public static int twice(int v) { return v * 2; } }";
    let (lib, lib_id) = fixture.add_java(declaration);
    let java = "package q; class User { int f() { return p.Lib.twice(p.Lib.twice(1)); } }";
    let kotlin = "package q\nfun use() = p.Lib.twice(p.Lib.twice(1))";
    let (java_file, java_id) = fixture.add_java(java);
    let (kotlin_file, kotlin_id) = fixture.add_kotlin(kotlin);
    fixture.seal_workspace();
    let db = fixture.db();
    let symbol = symbol_at(db, lib, at(declaration, "twice", 0)).unwrap();
    let key = SymbolId::of(db, &symbol).unwrap().index_key();
    *logs.lock() = Some(Vec::new());
    let references = find_references(db, &symbol, true);
    let ran = logs.lock().take().unwrap();
    assert!(
        ran.iter()
            .any(|entry| entry.contains("confirmed_references("))
    );
    assert_eq!(
        references
            .iter()
            .map(|reference| reference.file)
            .collect::<Vec<_>>(),
        [lib_id, java_id, java_id, kotlin_id, kotlin_id]
    );
    assert_eq!(references[0].kind, ReferenceKind::Declaration);
    *logs.lock() = Some(Vec::new());
    assert_eq!(find_references(db, &symbol, true), references);
    let ran = logs.lock().take().unwrap();
    assert!(
        !ran.iter()
            .any(|entry| entry.contains("confirmed_references("))
    );
    for (file, source) in [(java_file, java), (kotlin_file, kotlin)] {
        let expected = [0, 1].map(|index| {
            (
                TextRange::at(at(source, "twice", index), TextSize::of("twice")),
                ReferenceKind::Read,
            )
        });
        assert!(archived(db, file, |_| ()).is_none());
        let list = file_usages(db, file);
        assert_eq!(
            list.of(&key)
                .map(|usage| (usage.range, usage.kind))
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(list.of("missing-key").count(), 0);
    }
    assert_eq!(usage_counts_for(db, |_| true).overall.get(&key), Some(&4));
    assert!(usage_counts_for(db, |_| false).overall.is_empty());
}

#[test]
fn usage_counts_omit_kotlin_operator_calls_without_written_names() {
    let text = "package p\nclass V { operator fun plus(other: V) = other }\nfun f(a: V) { a + a\n a + a\n a.plus(a) }";
    let (mut fixture, file) = TestDb::single_kotlin(text);
    fixture.seal_workspace();
    let db = fixture.db();
    let symbol = symbol_at(db, file, at(text, "plus", 0)).unwrap();
    let key = SymbolId::of(db, &symbol).unwrap().index_key();
    let list = file_usages(db, file);
    assert_eq!(
        list.of(&key)
            .filter(|usage| usage.kind == ReferenceKind::Operator)
            .count(),
        2
    );
    assert_eq!(
        list.of(&key)
            .filter(|usage| usage.kind == ReferenceKind::Read)
            .count(),
        1
    );
    assert_eq!(usage_counts_for(db, |_| true).overall.get(&key), Some(&1));
}

#[test]
fn call_members_select_resolved_methods_and_constructors() {
    for (language, text) in [
        (
            Language::Java,
            "class NoCtor {} class A { A() {} int g() { return 1; } int f() { A a = new A(); new NoCtor(); return a.g(); } }",
        ),
        (
            Language::Kotlin,
            "class NoCtor; class A(val n: Int) { fun g() = 1 }; fun f(): Int { val a = A(1); NoCtor(); return a.g() }",
        ),
    ] {
        let mut fixture = TestDb::new();
        let (file, _) = fixture.add_file_lang(text, language);
        fixture.seal_workspace();
        let db = fixture.db();
        let DefKind::Function(method) = symbol_at(db, file, at(text, "g()", 0)).unwrap() else {
            panic!("expected a member");
        };
        let mut methods = 0;
        let mut constructors = 0;
        let mut implicit = 0;
        for body in file_bodies(db, file) {
            let inference = vlie_inference_bodies::inference(db, body);
            let lowered = vlie_hir_queries::function_body(db, body);
            for (expr, expression) in lowered.body.exprs.iter() {
                let default_constructor = match expression {
                    vlie_hir_queries::Expr::New { type_ref, .. } => matches!(
                        type_ref.unannotated(),
                        vlie_item_tree::TypeRef::Named { name, .. } if name.as_str() == "NoCtor"
                    ),
                    vlie_hir_queries::Expr::Call { method_name, .. } => method_name == "NoCtor",
                    _ => false,
                };
                if default_constructor {
                    assert!(call_member(&inference, expr).is_none());
                    implicit += 1;
                }
            }
            for (expr, def) in inference.call_resolutions.iter() {
                match def.kind {
                    DefKind::Function(member) => {
                        assert_eq!(call_member(&inference, expr), Some(member));
                        if member == method {
                            methods += 1;
                        }
                    }
                    DefKind::Constructor(member) => {
                        assert_eq!(call_member(&inference, expr), Some(member));
                        constructors += 1;
                    }
                    _ => assert!(call_member(&inference, expr).is_none()),
                }
            }
            for (expr, def) in inference.constructor_resolutions() {
                let DefKind::Constructor(member) = def.kind else {
                    continue;
                };
                assert_eq!(call_member(&inference, *expr), Some(member));
                constructors += 1;
            }
        }
        assert!(methods > 0);
        assert!(constructors > 0, "{language:?}");
        assert!(implicit > 0, "{language:?}");
    }
}

#[test]
fn function_interface_erasure_selects_numbered_or_high_arity_jvm_interfaces() {
    use vlie_binary_declarations::{ClassStub, MemberSignature, MemberStub, TypeRef};
    use vlie_ide_symbol_queries::symbol::library_key;

    for (name, expected) in [
        ("kotlin.Function0", "Function0"),
        ("kotlin.jvm.functions.Function22", "Function22"),
        ("kotlin.Function23", "FunctionN"),
        ("kotlin.FunctionN", "FunctionN"),
        ("kotlin.coroutines.SuspendFunction3", "Function4"),
    ] {
        let stub = ClassStub {
            fqn: "p.Box".into(),
            members: vec![MemberStub {
                name: "take".into(),
                signature: MemberSignature {
                    param_types: vec![TypeRef::Single(name.into())],
                    ..Default::default()
                },
                ..Default::default()
            }],
            ..Default::default()
        };
        let (key, _) = library_key::keys(&stub, "p/Box", 0).unwrap();
        assert_eq!(
            key,
            format!("p/Box#take:(Lkotlin/jvm/functions/{expected};)V")
        );
    }
}

#[test]
fn memo_budget_flush_evicts_owned_reference_and_usage_queries() {
    use salsa::Setter as _;
    use vlie_core::{ContentHash, MemoBudget};
    use vlie_salsa::SourceText;

    let logs = Arc::new(Mutex::new(None));
    let mut fixture = TestDb::with_logs(logs.clone());
    let lib = "package p; public class Lib { public static int twice(int v) { return v * 2; } }";
    let (definition, _) = fixture.add_java(lib);
    let (one, _) = fixture.add_java("package q; class One { int f() { return p.Lib.twice(1); } }");
    let (two, _) = fixture.add_java("package q; class Two { int f() { return p.Lib.twice(2); } }");
    let (other, _) = fixture.add_java("class Other { int f() { return 1; } }");
    fixture.seal_workspace();
    let key = {
        let db = fixture.db();
        let symbol = symbol_at(db, definition, at(lib, "twice", 0)).unwrap();
        SymbolId::of(db, &symbol).unwrap().index_key()
    };
    let references = |fixture: &TestDb| {
        let db = fixture.db();
        let symbol = symbol_at(db, definition, at(lib, "twice", 0)).unwrap();
        find_references(db, &symbol, false)
    };
    for file in [one, two] {
        assert_eq!(file_usages(fixture.db(), file).of(&key).count(), 1);
    }
    let expected = references(&fixture);
    assert_eq!(expected.len(), 2);
    vlie_ide_symbol_queries::set_memo_capacity(fixture.db_mut(), MemoBudget::Flush);
    let edit = "class Other { int f() { return 2; } }";
    other.set_text(fixture.db_mut()).to(SourceText::from(edit));
    other
        .set_content_hash(fixture.db_mut())
        .to(ContentHash::of(edit));
    *logs.lock() = Some(Vec::new());
    assert_eq!(file_usages(fixture.db(), one).of(&key).count(), 1);
    assert_eq!(references(&fixture), expected);
    let ran = logs.lock().take().unwrap();
    assert!(ran.iter().any(|entry| entry.contains("file_usages(")));
    assert!(
        ran.iter()
            .any(|entry| entry.contains("confirmed_references("))
    );
    vlie_ide_symbol_queries::set_memo_capacity(
        fixture.db_mut(),
        MemoBudget::Restore {
            threads: 2,
            scale: 1,
        },
    );
    let edit = "class Other { int f() { return 3; } }";
    for file in [one, two] {
        assert_eq!(file_usages(fixture.db(), file).of(&key).count(), 1);
    }
    assert_eq!(references(&fixture), expected);
    other.set_text(fixture.db_mut()).to(SourceText::from(edit));
    other
        .set_content_hash(fixture.db_mut())
        .to(ContentHash::of(edit));
    *logs.lock() = Some(Vec::new());
    assert_eq!(references(&fixture), expected);
    let ran = logs.lock().take().unwrap();
    assert!(
        !ran.iter()
            .any(|entry| entry.contains("confirmed_references("))
    );
}

#[test]
fn streaming_reference_search_cancellation_aborts_after_the_delivered_file_and_recovers() {
    use std::panic::AssertUnwindSafe;
    use vlie_ide_symbol_queries::navigation::symbol_view;
    use vlie_ide_symbol_queries::references::find_references_by_file_in;
    use vlie_salsa::{CallCancellation, Cancelled};

    let mut fixture = TestDb::new();
    let (definition, _) =
        fixture.add_java("package p; public class A { public static void call() {} }");
    let (_, first) = fixture.add_java("class One { void f() { p.A.call(); } }");
    let (_, second) = fixture.add_java("class Two { void f() { p.A.call(); } }");
    fixture.seal_workspace();
    let db = fixture.db();
    let text = definition.content(db);
    let symbol = symbol_at(db, definition, at(text, "call", 0)).unwrap();
    let complete = find_references(db, &symbol, false);
    assert_eq!(
        complete
            .iter()
            .map(|reference| reference.file)
            .collect::<Vec<_>>(),
        [first, second]
    );
    // Each finite call uses a cloned Salsa handle. A local cancellation
    // stops that handle; the workspace handle can serve subsequent calls.
    let handle = db.clone();
    let call_symbol = symbol_at(&handle, definition, at(text, "call", 0)).unwrap();
    let view = symbol_view(&handle, definition);
    let cancel = CallCancellation::default();
    cancel.attach(&handle);
    let mut delivered = Vec::new();
    let caught = Cancelled::catch(AssertUnwindSafe(|| {
        find_references_by_file_in(&handle, view, &[call_symbol], false, &mut |batch| {
            delivered.extend_from_slice(batch);
            cancel.cancel();
        });
    }));
    assert!(matches!(caught, Err(Cancelled::Local)));
    assert!(cancel.finish());
    assert_eq!(delivered, complete[..1]);
    assert_eq!(find_references(db, &symbol, false), complete);
}
