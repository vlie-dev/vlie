// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests for `signature/mod.rs`: `ChangeSignature` provider
//! lifecycle, `offer_range` cursor positions, `change_signature`,
//! `change_signature_with_answers`, stale `SymbolId`, non-callable / library /
//! binary / synthesized / entry-point / native refusals, availability-level
//! checks, and multi-file Java+Kotlin transactions.

use std::collections::BTreeMap;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_formatter::FormatOptions;
use vlie_ide_change_signature::refactor_signature::family::override_family;
use vlie_ide_change_signature::refactor_signature::options::ParameterChange;
use vlie_ide_change_signature::refactor_signature::{
    ChangeSignature, ChangeSignatureOptions, OPT_ACCESS, OPT_NAME, OPT_PARAMETERS, OPT_RETURN_TYPE,
    OPT_THROWS, change_signature, change_signature_with_answers, read_current_signature,
};
use vlie_ide_edit::code_action_api::{CodeActionData, CodeActionKind, CodeActionProvider, Refusal};
use vlie_ide_edit::transaction::{TransactionError, apply};
use vlie_ide_symbol_queries::navigation::{symbol_at, symbol_view};
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_salsa::{ClasspathInput, TestDb};

use super::{apply_and_check, collect_error_multiset, find_symbol, render_workspace, workspace};

#[test]
fn provider_metadata_kind_languages_id_and_requires_input_prompt() {
    assert_eq!(ChangeSignature.kind(), CodeActionKind::Rewrite);
    assert_eq!(ChangeSignature.languages(), &[Language::Java]);

    let writer = workspace("Box.java", "class Box { void f() {} }");
    let db = writer.test_db().db();
    let (file, sym) = find_symbol(&writer, "f()");
    let target = SymbolId::of(db, &sym).unwrap();

    let cs_data = CodeActionData::ChangeSignature {
        target,
        options: BTreeMap::new(),
    };
    assert_eq!(ChangeSignature.id(&cs_data), "change-signature");
    assert!(ChangeSignature.requires_input_prompt(&cs_data));

    let other_data = CodeActionData::AddImport {
        fqn: SmolStr::new_static("java.util.List"),
    };
    assert!(!ChangeSignature.requires_input_prompt(&other_data));
    assert!(
        ChangeSignature
            .compute(&[], db, file, &other_data, &FormatOptions::default())
            .is_none()
    );
    assert!(
        ChangeSignature
            .compute_with_options(&[], db, file, &other_data, &FormatOptions::default(), &[])
            .is_none()
    );
}

#[test]
fn offer_range_triggers_on_header_parts_and_calls_but_not_body_or_non_callables() {
    let src = "\
class Base {
    Base(int x) {}
}
class Box extends Base {
    int field = 1;
    Box(int x) {
        super(x);
    }
    Box() {
        this(1);
    }
    public int compute(int a) {
        int local = a + 1;
        return local;
    }
    int use(Box other) {
        Box b = new Box(2);
        return other.compute(b.field);
    }
}";
    let writer = workspace("Box.java", src);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let text = file.content(db);

    let offer_at = |needle: &str| {
        let off = TextSize::try_from(text.find(needle).unwrap()).unwrap();
        ChangeSignature.offer_range(db, file, TextRange::empty(off))
    };

    // Method header positions: modifier, return type, name, parameter.
    for needle in [
        "public int compute",
        "int compute(",
        "compute(int a)",
        "int a)",
    ] {
        let offers = offer_at(needle);
        assert_eq!(offers.len(), 1, "expected offer at `{needle}`");
        assert_eq!(offers[0].0, "Change signature of 'compute'");
    }

    // Cursor right after method name (`range.start() - 1` fallback).
    let after_name =
        TextSize::try_from(text.find("compute(int a)").unwrap() + "compute".len()).unwrap();
    let after_offers = ChangeSignature.offer_range(db, file, TextRange::empty(after_name));
    assert_eq!(after_offers.len(), 1);
    assert_eq!(after_offers[0].0, "Change signature of 'compute'");

    // Constructor header, `new Box(2)`, `this(1)`, `super(x)`, and qualified call.
    assert_eq!(
        offer_at("Box(int x) {\n        super")[0].0,
        "Change signature of 'Box'"
    );
    assert_eq!(offer_at("new Box(2)")[0].0, "Change signature of 'Box'");
    assert_eq!(offer_at("this(1)")[0].0, "Change signature of 'Box'");
    assert_eq!(offer_at("super(x)")[0].0, "Change signature of 'Base'");
    assert_eq!(
        offer_at("other.compute(b.field)")[0].0,
        "Change signature of 'compute'"
    );

    // Non-callable / inside-body positions must NOT offer ChangeSignature.
    for needle in [
        "class Box",
        "int field = 1",
        "int local = a + 1",
        "return local;",
    ] {
        let offers = offer_at(needle);
        assert!(
            offers.is_empty(),
            "must not offer at `{needle}`, got {offers:?}"
        );
    }
}

#[test]
fn offer_range_returns_empty_for_kotlin_file_and_library_methods() {
    let kt_src = "class Kt { fun work(a: Int): Int = a }";
    let kt_writer = workspace("Kt.kt", kt_src);
    let kt_db = kt_writer.test_db().db();
    let kt_file = kt_writer.source_file(0);
    let kt_off = TextSize::try_from(kt_file.content(kt_db).find("work(a: Int)").unwrap()).unwrap();
    assert!(
        ChangeSignature
            .offer_range(kt_db, kt_file, TextRange::empty(kt_off))
            .is_empty()
    );

    // Library method call and library supertype override are not offered.
    let archives = std::sync::Arc::new(vlie_test_mocks::MemoryArchiveReader::new());
    let jar = archives.insert_abstract_class("/memory/api.jar", "lib/Api", &[("go", "(I)V")]);
    let src = "\
package p;
public class Impl extends lib.Api {
    public void go(int a) {}
    void use(lib.Api api) { api.go(1); }
}";
    let mut db = TestDb::new();
    db.db_mut().set_archive_reader(archives);
    let (file, _) = db.add_file_at("p/Impl.java", src, Language::Java);
    db.seal_workspace();
    let cp = ClasspathInput::new(db.db(), vec![jar].into());
    db.db_mut().set_classpath(cp);

    let decl_off = TextSize::try_from(src.find("go(int a)").unwrap()).unwrap();
    assert!(
        ChangeSignature
            .offer_range(db.db(), file, TextRange::empty(decl_off))
            .is_empty()
    );
    let call_off = TextSize::try_from(src.find("go(1)").unwrap()).unwrap();
    assert!(
        ChangeSignature
            .offer_range(db.db(), file, TextRange::empty(call_off))
            .is_empty()
    );
}

#[test]
fn change_signature_with_answers_returns_stale_content_for_deleted_or_non_callable_symbol() {
    let src = "\
class Box {
    int field = 1;
    void target(int a) {}
}";
    let mut writer = workspace("Box.java", src);
    let (target_id, field_id, class_id, file_id) = {
        let db = writer.test_db().db();
        let (file, target_sym) = find_symbol(&writer, "target(int a)");
        let (_, field_sym) = find_symbol(&writer, "field = 1");
        let (_, class_sym) = find_symbol(&writer, "Box {");
        (
            SymbolId::of(db, &target_sym).unwrap(),
            SymbolId::of(db, &field_sym).unwrap(),
            SymbolId::of(db, &class_sym).unwrap(),
            file.file_id(db),
        )
    };

    let mut answers = BTreeMap::new();
    answers.insert(
        SmolStr::new_static(OPT_NAME),
        SmolStr::new_static("renamed"),
    );

    // Field and class SymbolIds are not functions/constructors -> StaleContent.
    {
        let db = writer.test_db().db();
        let file = writer.source_file(0);
        assert_eq!(
            change_signature_with_answers(db, file, &field_id, &answers, &FormatOptions::default()),
            Err(TransactionError::StaleContent(file_id))
        );
        assert_eq!(
            change_signature_with_answers(db, file, &class_id, &answers, &FormatOptions::default()),
            Err(TransactionError::StaleContent(file_id))
        );
    }

    // Mutate file so `target` no longer exists -> StaleContent.
    writer.set_file_text(0, "class Box { int field = 1; }");
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    assert_eq!(
        change_signature_with_answers(db, file, &target_id, &answers, &FormatOptions::default()),
        Err(TransactionError::StaleContent(file_id))
    );

    // Provider `options` also returns empty for stale target.
    let stale_data = CodeActionData::ChangeSignature {
        target: target_id,
        options: BTreeMap::new(),
    };
    assert!(ChangeSignature.options(db, file, &stale_data).is_empty());
}

#[test]
fn change_signature_refuses_non_callable_native_entry_point_and_synthesized_ctor() {
    let src = "\
public class App {
    int count = 0;
    public static void main(String[] args) {}
    public native void nativeOp(int x);
}
class ImplicitCtor {
    void use() { new ImplicitCtor(); }
}";
    let writer = workspace("App.java", src);
    let db = writer.test_db().db();
    let opts = ChangeSignatureOptions {
        name: Some("other".into()),
        ..Default::default()
    };

    // Non-callable DefKind (field) -> NotACall.
    let (file, field_sym) = find_symbol(&writer, "count = 0");
    assert_eq!(
        change_signature(db, file, field_sym, &opts, &FormatOptions::default()),
        Err(TransactionError::Refused(Refusal::NotACall))
    );

    // `public static void main(String[] args)` -> EntryPoint.
    let (_, main_sym) = find_symbol(&writer, "main(String[] args)");
    assert_eq!(
        change_signature(db, file, main_sym, &opts, &FormatOptions::default()),
        Err(TransactionError::Refused(Refusal::EntryPoint))
    );

    // `native` method -> Native.
    let (_, native_sym) = find_symbol(&writer, "nativeOp(int x)");
    assert_eq!(
        change_signature(db, file, native_sym, &opts, &FormatOptions::default()),
        Err(TransactionError::Refused(Refusal::Native))
    );

    // Synthesized default constructor has no CST declaration -> not offered.
    let off = TextSize::try_from(file.content(db).find("new ImplicitCtor()").unwrap() + 4).unwrap();
    assert!(
        ChangeSignature
            .offer_range(db, file, TextRange::empty(off))
            .is_empty()
    );
}

#[test]
fn compute_with_options_merges_and_overrides_data_options() {
    let src = "\
class Box {
    int compute(int a) { return a; }
    int use() { return compute(3); }
}";
    let writer = workspace("Box.java", src);
    let db = writer.test_db().db();
    let (file, sym) = find_symbol(&writer, "compute(int a)");
    let target = SymbolId::of(db, &sym).unwrap();

    let mut base_options = BTreeMap::new();
    base_options.insert(SmolStr::new_static(OPT_NAME), SmolStr::new_static("first"));
    base_options.insert(
        SmolStr::new_static(OPT_PARAMETERS),
        SmolStr::new_static("#0, int extra = 5"),
    );
    let data = CodeActionData::ChangeSignature {
        target,
        options: base_options,
    };

    // `refactor_options` overrides `OPT_NAME` while keeping `OPT_PARAMETERS` from `data.options`.
    let tx = ChangeSignature
        .compute_with_options(
            &[],
            db,
            file,
            &data,
            &FormatOptions::default(),
            &[(OPT_NAME.to_owned(), "second".to_owned())],
        )
        .unwrap()
        .unwrap();
    assert_eq!(tx.label, "Change signature of 'compute'");
    let edited = apply(file.content(db), &tx.file_edits[0].edits);
    assert!(
        edited.contains("int second(int a, int extra) { return a; }"),
        "{edited}"
    );
    assert!(edited.contains("return second(3, 5);"), "{edited}");
}

#[test]
fn read_current_signature_extracts_method_and_constructor_metadata() {
    let src = "\
import java.io.IOException;
public class Box {
    protected Box(int a, String... tags) throws IOException {}
    public String[] render(int count[]) throws IOException { return null; }
}";
    let writer = workspace("Box.java", src);
    let db = writer.test_db().db();

    let (file, ctor_sym) = find_symbol(&writer, "Box(int a");
    let ctor_family = override_family(db, symbol_view(db, file), ctor_sym).unwrap();
    let ctor_sig = read_current_signature(db, &ctor_family[0]).unwrap();
    assert!(ctor_sig.is_constructor);
    assert_eq!(ctor_sig.name, "Box");
    assert_eq!(ctor_sig.return_type, None);
    assert_eq!(ctor_sig.params.len(), 2);
    assert!(!ctor_sig.params[0].is_vararg);
    assert!(ctor_sig.params[1].is_vararg);
    assert_eq!(ctor_sig.throws, vec![SmolStr::new_static("IOException")]);

    let (_, method_sym) = find_symbol(&writer, "render(int count[])");
    let method_family = override_family(db, symbol_view(db, file), method_sym).unwrap();
    let method_sig = read_current_signature(db, &method_family[0]).unwrap();
    assert!(!method_sig.is_constructor);
    assert_eq!(method_sig.name, "render");
    assert_eq!(method_sig.return_type.as_deref(), Some("String[]"));
    assert_eq!(method_sig.params[0].ty, "int[]");
    assert_eq!(method_sig.params[0].name, "count");
    assert_eq!(method_sig.throws, vec![SmolStr::new_static("IOException")]);
}

#[test]
fn multi_file_transaction_updates_java_interface_impl_kotlin_impl_and_all_callers() {
    let src = "\
package p;
public interface Greeter {
    String greet(String name);
    void marker();
}
// file: p/JavaGreeter.java
package p;
public class JavaGreeter implements Greeter {
    @Override
    public String greet(String name) {
        return \"hi \" + name;
    }
    @Override
    public void marker() {}
}
// file: p/KtGreeter.kt
package p
class KtGreeter : Greeter {
    override fun greet(name: String): String = \"hello $name\"
    override fun marker() {}
}
// file: q/JavaCaller.java
package q;
import p.Greeter;
public class JavaCaller {
    String run(Greeter g) {
        return g.greet(\"world\");
    }
}
// file: q/KtCaller.kt
package q
import p.Greeter
fun callGreeter(g: Greeter): String = g.greet(\"kt\")";

    let mut writer = workspace("p/Greeter.java", src);
    let old_errors = collect_error_multiset(&writer);
    let tx = {
        let db = writer.test_db().db();
        let (file, sym) = find_symbol(&writer, "greet(String name)");
        let target = SymbolId::of(db, &sym).unwrap();
        let mut answers = BTreeMap::new();
        answers.insert(
            SmolStr::new_static(OPT_NAME),
            SmolStr::new_static("welcome"),
        );
        answers.insert(
            SmolStr::new_static(OPT_PARAMETERS),
            SmolStr::new_static("#0, int times = 1"),
        );
        change_signature_with_answers(db, file, &target, &answers, &FormatOptions::default())
            .expect("multi-file transaction")
    };

    assert_eq!(tx.label, "Change signature of 'greet'");
    assert_eq!(
        tx.file_edits.len(),
        5,
        "all 5 workspace files should be edited"
    );
    apply_and_check(&mut writer, &tx, &old_errors);
    let rendered = render_workspace(&writer);
    assert!(
        rendered.contains("String welcome(String name, int times);"),
        "{rendered}"
    );
    assert!(
        rendered.contains("public String welcome(String name, int times)"),
        "{rendered}"
    );
    assert!(
        rendered.contains("override fun welcome(name: String, times: Int): String"),
        "{rendered}"
    );
    assert!(rendered.contains("g.welcome(\"world\", 1)"), "{rendered}");
    assert!(rendered.contains("g.welcome(\"kt\", 1)"), "{rendered}");
}

#[test]
fn multi_file_constructor_transaction_updates_java_and_kotlin_callers_and_subclasses() {
    let src = "\
package p;
public class Base {
    public Base(int x) {}
}
// file: p/JavaSub.java
package p;
public class JavaSub extends Base {
    public JavaSub(int x) {
        super(x);
    }
}
// file: p/KtSub.kt
package p
class KtSub(x: Int) : Base(x)
// file: q/Factory.java
package q;
import p.Base;
public class Factory {
    Base make() { return new Base(7); }
}";

    let mut writer = workspace("p/Base.java", src);
    let old_errors = collect_error_multiset(&writer);
    let tx = {
        let db = writer.test_db().db();
        let (file, sym) = find_symbol(&writer, "Base(int x)");
        let opts = ChangeSignatureOptions {
            parameters: Some(vec![
                ParameterChange::Existing {
                    old_index: 0,
                    new_type: None,
                    new_name: None,
                    is_vararg: None,
                },
                ParameterChange::Added {
                    ty: "String".into(),
                    name: "label".into(),
                    default_value: "\"init\"".into(),
                    is_vararg: false,
                },
            ]),
            ..Default::default()
        };
        change_signature(db, file, sym, &opts, &FormatOptions::default())
            .expect("constructor multi-file tx")
    };

    assert_eq!(tx.label, "Change signature of 'Base'");
    assert_eq!(tx.file_edits.len(), 4);
    apply_and_check(&mut writer, &tx, &old_errors);
    let rendered = render_workspace(&writer);
    assert!(
        rendered.contains("public Base(int x, String label) {}"),
        "{rendered}"
    );
    assert!(rendered.contains("super(x, \"init\");"), "{rendered}");
    assert!(rendered.contains("Base(x, \"init\")"), "{rendered}");
    assert!(rendered.contains("new Base(7, \"init\")"), "{rendered}");
}

#[test]
fn multi_file_transaction_adds_imports_for_cross_package_types() {
    let src = "\
package a;
public class Token {}
// file: b/Api.java
package b;
import a.Token;
public interface Api {
    Object process();
    void marker();
}
// file: c/Impl.java
package c;
import b.Api;
public class Impl implements Api {
    @Override
    public Object process() { return null; }
    @Override
    public void marker() {}
}";
    let mut writer = workspace("a/Token.java", src);
    let old_errors = collect_error_multiset(&writer);
    let tx = {
        let db = writer.test_db().db();
        let api_file = writer.source_file(1);
        let off = TextSize::try_from(api_file.content(db).find("process()").unwrap()).unwrap();
        let sym = symbol_at(db, api_file, off).unwrap();
        let target = SymbolId::of(db, &sym).unwrap();
        let mut answers = BTreeMap::new();
        answers.insert(
            SmolStr::new_static(OPT_RETURN_TYPE),
            SmolStr::new_static("Token"),
        );
        answers.insert(
            SmolStr::new_static(OPT_PARAMETERS),
            SmolStr::new_static("Token tok = null"),
        );
        change_signature_with_answers(db, api_file, &target, &answers, &FormatOptions::default())
            .expect("cross-package import tx")
    };
    apply_and_check(&mut writer, &tx, &old_errors);
    let rendered = render_workspace(&writer);
    assert!(rendered.contains("Token process(Token tok);"), "{rendered}");
    assert!(rendered.contains("import a.Token;"), "{rendered}");
    assert!(
        rendered.contains("public Token process(Token tok) { return null; }"),
        "{rendered}"
    );
}

#[test]
fn multi_file_refusal_is_atomic_when_remote_caller_fails_exception_check() {
    let src = "\
package p;
import java.io.IOException;
public class Service {
    public void ping() {}
}
// file: q/GoodCaller.java
package q;
import java.io.IOException;
import p.Service;
public class GoodCaller {
    void ok(Service s) throws IOException { s.ping(); }
}
// file: q/BadCaller.java
package q;
import p.Service;
public class BadCaller {
    void bad(Service s) { s.ping(); }
}";
    let writer = workspace("p/Service.java", src);
    let db = writer.test_db().db();
    let (file, sym) = find_symbol(&writer, "ping()");
    let target = SymbolId::of(db, &sym).unwrap();
    let mut answers = BTreeMap::new();
    answers.insert(
        SmolStr::new_static(OPT_THROWS),
        SmolStr::new_static("IOException"),
    );
    answers.insert(
        SmolStr::new_static(OPT_ACCESS),
        SmolStr::new_static("public"),
    );
    let res = change_signature_with_answers(db, file, &target, &answers, &FormatOptions::default());
    assert_eq!(
        res,
        Err(TransactionError::Refused(Refusal::UnhandledException(
            "IOException".into()
        )))
    );
}
