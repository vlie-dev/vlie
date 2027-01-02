// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Focused `UsageContext::expected` tests covering Kotlin named/defaulted/
//! vararg/trailing-lambda/inherited/compiled arguments, non-varargs extra
//! arguments, explicit supertype locals, and Java LVTI `var` across target
//! Java versions.

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use vlie_analysis_references::references::{
    UsageContext, file_references, file_references_with_contexts,
};
use vlie_analysis_symbols::navigation::symbol_at;
use vlie_core::{JavaVersion, Language, TargetVersions};
use vlie_hir_queries::DefKind;
use vlie_salsa::{ClasspathInput, LanguageVersions, SourceFile, TestDb, TypeId, VlieDatabase};
use vlie_test_mocks::MemoryArchiveReader;

fn offset_of(source: &str, needle: &str) -> TextSize {
    let byte = source
        .find(needle)
        .unwrap_or_else(|| panic!("needle {needle:?} not found in:\n{source}"));
    TextSize::try_from(byte).expect("offset fits in TextSize")
}

fn type_id_at<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    source: &str,
    needle: &str,
) -> TypeId<'db> {
    match symbol_at(db, file, offset_of(source, needle)) {
        Some(DefKind::Type(tid)) => tid,
        _ => panic!("expected Type at {needle:?}"),
    }
}

fn set_java_version(db: &mut TestDb, java: JavaVersion) {
    let versions = LanguageVersions::new(
        db.db(),
        Default::default(),
        TargetVersions {
            java,
            ..TargetVersions::default()
        },
    );
    db.db_mut().set_language_versions(versions);
}

#[test]
fn kotlin_named_reordered_and_defaulted_arguments_resolve_expected_classes() {
    let src = "\
class Alpha
class Beta
class PairBox(val first: Alpha = Alpha(), val second: Beta = Beta())
class Sink {
    fun accept(first: Alpha = Alpha(), second: Beta = Beta()) {}
    fun caller(a: Alpha, b: Beta) {
        accept(second = b, first = a)
        accept(second = b)
        PairBox(second = b, first = a)
        PairBox(second = b)
    }
}
";
    let (mut db, file) = TestDb::single_kotlin(src);
    db.seal_workspace();

    let alpha_tid = type_id_at(db.db(), file, src, "Alpha\n");
    let beta_tid = type_id_at(db.db(), file, src, "Beta\n");
    assert_ne!(alpha_tid, beta_tid);

    let (refs, contexts) = file_references_with_contexts(db.db(), file);
    assert!(refs == *file_references(db.db(), file));

    let reordered_b = TextRange::at(
        offset_of(src, "accept(second = b, first = a)") + TextSize::from(16),
        TextSize::from(1),
    );
    let reordered_a = TextRange::at(
        offset_of(src, "accept(second = b, first = a)") + TextSize::from(27),
        TextSize::from(1),
    );
    let defaulted_b = TextRange::at(
        offset_of(src, "accept(second = b)") + TextSize::from(16),
        TextSize::from(1),
    );
    let ctor_reordered_b = TextRange::at(
        offset_of(src, "PairBox(second = b, first = a)") + TextSize::from(17),
        TextSize::from(1),
    );
    let ctor_reordered_a = TextRange::at(
        offset_of(src, "PairBox(second = b, first = a)") + TextSize::from(28),
        TextSize::from(1),
    );
    let ctor_defaulted_b = TextRange::at(
        offset_of(src, "PairBox(second = b)") + TextSize::from(17),
        TextSize::from(1),
    );

    assert_eq!(
        contexts.get(&reordered_b),
        Some(&UsageContext {
            receiver: None,
            expected: Some(beta_tid),
        })
    );
    assert_eq!(
        contexts.get(&reordered_a),
        Some(&UsageContext {
            receiver: None,
            expected: Some(alpha_tid),
        })
    );
    assert_eq!(
        contexts.get(&defaulted_b),
        Some(&UsageContext {
            receiver: None,
            expected: Some(beta_tid),
        })
    );
    assert_eq!(
        contexts.get(&ctor_reordered_b),
        Some(&UsageContext {
            receiver: None,
            expected: Some(beta_tid),
        })
    );
    assert_eq!(
        contexts.get(&ctor_reordered_a),
        Some(&UsageContext {
            receiver: None,
            expected: Some(alpha_tid),
        })
    );
    assert_eq!(
        contexts.get(&ctor_defaulted_b),
        Some(&UsageContext {
            receiver: None,
            expected: Some(beta_tid),
        })
    );
}

#[test]
fn kotlin_non_trailing_vararg_maps_all_vararg_elements_and_named_tail() {
    let src = "\
class Alpha
class Beta
class Sink {
    fun collect(vararg rest: Alpha, last: Beta) {}
    fun caller(a1: Alpha, a2: Alpha, b: Beta) {
        collect(a1, a2, last = b)
        collect(last = b)
    }
}
";
    let (mut db, file) = TestDb::single_kotlin(src);
    db.seal_workspace();

    let alpha_tid = type_id_at(db.db(), file, src, "Alpha\n");
    let beta_tid = type_id_at(db.db(), file, src, "Beta\n");
    assert_ne!(alpha_tid, beta_tid);

    let (_, contexts) = file_references_with_contexts(db.db(), file);

    let arg_a1 = TextRange::at(
        offset_of(src, "collect(a1, a2, last = b)") + TextSize::from(8),
        TextSize::from(2),
    );
    let arg_a2 = TextRange::at(
        offset_of(src, "collect(a1, a2, last = b)") + TextSize::from(12),
        TextSize::from(2),
    );
    let arg_b = TextRange::at(
        offset_of(src, "collect(a1, a2, last = b)") + TextSize::from(23),
        TextSize::from(1),
    );
    let only_b = TextRange::at(
        offset_of(src, "collect(last = b)") + TextSize::from(15),
        TextSize::from(1),
    );

    assert_eq!(
        contexts.get(&arg_a1),
        Some(&UsageContext {
            receiver: None,
            expected: Some(alpha_tid),
        })
    );
    assert_eq!(
        contexts.get(&arg_a2),
        Some(&UsageContext {
            receiver: None,
            expected: Some(alpha_tid),
        })
    );
    assert_eq!(
        contexts.get(&arg_b),
        Some(&UsageContext {
            receiver: None,
            expected: Some(beta_tid),
        })
    );
    assert_eq!(
        contexts.get(&only_b),
        Some(&UsageContext {
            receiver: None,
            expected: Some(beta_tid),
        })
    );
}

#[test]
fn kotlin_trailing_lambda_after_omitted_defaults_and_varargs_maps_cleanly() {
    let src = "\
class Alpha
class Beta
fun interface Action { fun run() }
class Sink {
    fun runSam(a: Alpha = Alpha(), b: Beta = Beta(), action: Action) {}
    fun runFn(a: Alpha = Alpha(), b: Beta = Beta(), block: () -> Unit) {}
    fun runVararg(vararg rest: Alpha, block: () -> Unit) {}
    fun makeB(): Beta = Beta()
    fun caller(a1: Alpha, a2: Alpha, b: Beta, action: Action) {
        runSam { }
        runSam(b = makeB()) { }
        runFn(b = b) { }
        runVararg(a1, a2) { }
        runSam(action = action)
    }
}
";
    let (mut db, file) = TestDb::single_kotlin(src);
    db.seal_workspace();

    let alpha_tid = type_id_at(db.db(), file, src, "Alpha\n");
    let beta_tid = type_id_at(db.db(), file, src, "Beta\n");
    let action_tid = type_id_at(db.db(), file, src, "Action {");
    let sink_tid = type_id_at(db.db(), file, src, "Sink {");

    let (_, contexts) = file_references_with_contexts(db.db(), file);

    let named_make_b = TextRange::at(
        offset_of(src, "runSam(b = makeB()) { }") + TextSize::from(11),
        TextSize::from(5),
    );
    let named_b = TextRange::at(
        offset_of(src, "runFn(b = b) { }") + TextSize::from(10),
        TextSize::from(1),
    );
    let vararg_a1 = TextRange::at(
        offset_of(src, "runVararg(a1, a2) { }") + TextSize::from(10),
        TextSize::from(2),
    );
    let vararg_a2 = TextRange::at(
        offset_of(src, "runVararg(a1, a2) { }") + TextSize::from(14),
        TextSize::from(2),
    );
    let named_action = TextRange::at(
        offset_of(src, "runSam(action = action)") + TextSize::from(16),
        TextSize::from(6),
    );

    assert_eq!(
        contexts.get(&named_make_b),
        Some(&UsageContext {
            receiver: Some(sink_tid),
            expected: Some(beta_tid),
        })
    );
    assert_eq!(
        contexts.get(&named_b),
        Some(&UsageContext {
            receiver: None,
            expected: Some(beta_tid),
        })
    );
    assert_eq!(
        contexts.get(&vararg_a1),
        Some(&UsageContext {
            receiver: None,
            expected: Some(alpha_tid),
        })
    );
    assert_eq!(
        contexts.get(&vararg_a2),
        Some(&UsageContext {
            receiver: None,
            expected: Some(alpha_tid),
        })
    );
    assert_eq!(
        contexts.get(&named_action),
        Some(&UsageContext {
            receiver: None,
            expected: Some(action_tid),
        })
    );
}

#[test]
fn kotlin_inherited_generic_method_substitutes_expected_parameter_class() {
    let src = "\
class Alpha
class Beta
open class Base<T> {
    fun take(x: T, y: Beta = Beta()) {}
}
class Sub : Base<Alpha>() {
    fun inside(a: Alpha, b: Beta) {
        take(a)
        take(y = b, x = a)
    }
}
class External {
    fun run(sub: Sub, a: Alpha, b: Beta) {
        sub.take(a)
        sub.take(y = b, x = a)
    }
}
";
    let (mut db, file) = TestDb::single_kotlin(src);
    db.seal_workspace();

    let alpha_tid = type_id_at(db.db(), file, src, "Alpha\n");
    let beta_tid = type_id_at(db.db(), file, src, "Beta\n");
    assert_ne!(alpha_tid, beta_tid);

    let (_, contexts) = file_references_with_contexts(db.db(), file);

    let inside_pos_a = TextRange::at(
        offset_of(src, "        take(a)") + TextSize::from(13),
        TextSize::from(1),
    );
    let inside_named_b = TextRange::at(
        offset_of(src, "        take(y = b, x = a)") + TextSize::from(17),
        TextSize::from(1),
    );
    let inside_named_a = TextRange::at(
        offset_of(src, "        take(y = b, x = a)") + TextSize::from(24),
        TextSize::from(1),
    );
    let ext_pos_a = TextRange::at(
        offset_of(src, "sub.take(a)") + TextSize::from(9),
        TextSize::from(1),
    );
    let ext_named_b = TextRange::at(
        offset_of(src, "sub.take(y = b, x = a)") + TextSize::from(13),
        TextSize::from(1),
    );
    let ext_named_a = TextRange::at(
        offset_of(src, "sub.take(y = b, x = a)") + TextSize::from(20),
        TextSize::from(1),
    );

    assert_eq!(
        contexts.get(&inside_pos_a),
        Some(&UsageContext {
            receiver: None,
            expected: Some(alpha_tid),
        })
    );
    assert_eq!(
        contexts.get(&inside_named_b),
        Some(&UsageContext {
            receiver: None,
            expected: Some(beta_tid),
        })
    );
    assert_eq!(
        contexts.get(&inside_named_a),
        Some(&UsageContext {
            receiver: None,
            expected: Some(alpha_tid),
        })
    );
    assert_eq!(
        contexts.get(&ext_pos_a),
        Some(&UsageContext {
            receiver: None,
            expected: Some(alpha_tid),
        })
    );
    assert_eq!(
        contexts.get(&ext_named_b),
        Some(&UsageContext {
            receiver: None,
            expected: Some(beta_tid),
        })
    );
    assert_eq!(
        contexts.get(&ext_named_a),
        Some(&UsageContext {
            receiver: None,
            expected: Some(alpha_tid),
        })
    );
}

#[test]
fn compiled_kotlin_binary_declaration_maps_named_and_defaulted_arguments() {
    let reader = Arc::new(MemoryArchiveReader::new());
    let assertions_jar = reader.add_zip_bytes(
        "kotlin-multifile-assertions.jar",
        include_bytes!(
            "../../../vlie-binary-library-tests/tests/fixtures/kotlin-multifile-assertions.jar"
        )
        .as_slice(),
    );
    let overrides_jar = reader.add_zip_bytes(
        "kotlin-overrides.jar",
        include_bytes!("../../../vlie-binary-library-tests/tests/fixtures/kotlin-overrides.jar")
            .as_slice(),
    );

    let src = "\
import lib.multifile.assertNull
import lib.overrides.Base

fun caller(msg: String, value: Any, base: Base, n: Int, l: Long) {
    assertNull(message = msg, actual = value)
    assertNull(actual = value)
    base.mix(b = l, a = msg, n = n)
}
";
    let mut db = TestDb::new();
    db.db_mut().set_archive_reader(reader);
    let classpath = ClasspathInput::new(db.db(), Arc::from([assertions_jar, overrides_jar]));
    db.db_mut().set_classpath(classpath);
    let (file, _) = db.add_file_at("UseCompiled.kt", src, Language::Kotlin);
    db.seal_workspace();

    let string_tid = type_id_at(db.db(), file, src, "String,");
    let any_tid = type_id_at(db.db(), file, src, "Any,");
    assert_ne!(string_tid, any_tid);

    let (_, contexts) = file_references_with_contexts(db.db(), file);

    let reordered_msg = TextRange::at(
        offset_of(src, "assertNull(message = msg, actual = value)") + TextSize::from(21),
        TextSize::from(3),
    );
    let reordered_val = TextRange::at(
        offset_of(src, "assertNull(message = msg, actual = value)") + TextSize::from(35),
        TextSize::from(5),
    );
    let defaulted_val = TextRange::at(
        offset_of(src, "assertNull(actual = value)") + TextSize::from(20),
        TextSize::from(5),
    );
    let member_reordered_msg = TextRange::at(
        offset_of(src, "base.mix(b = l, a = msg, n = n)") + TextSize::from(20),
        TextSize::from(3),
    );

    assert_eq!(
        contexts.get(&reordered_msg),
        Some(&UsageContext {
            receiver: None,
            expected: Some(string_tid),
        })
    );
    assert_eq!(
        contexts.get(&reordered_val),
        Some(&UsageContext {
            receiver: None,
            expected: Some(any_tid),
        })
    );
    assert_eq!(
        contexts.get(&defaulted_val),
        Some(&UsageContext {
            receiver: None,
            expected: Some(any_tid),
        })
    );
    assert_eq!(
        contexts.get(&member_reordered_msg),
        Some(&UsageContext {
            receiver: None,
            expected: Some(string_tid),
        })
    );
}

#[test]
fn non_varargs_extra_positional_argument_does_not_clamp_while_varargs_does() {
    let java_src = "\
class Param {}
class Other {}
class Sink {
    void acceptOne(Param p) {}
    void acceptMany(Other first, Param... rest) {}
}
class Caller {
    void run(Sink sink, Param p, Other o) {
        sink.acceptOne(p);
        sink.acceptOne(p, o);
        sink.acceptMany(o, p, p);
    }
}
";
    let kt_src = "\
class KParam
class KOther
class KtSink {
    fun acceptOne(p: KParam) {}
}
fun run(sink: KtSink, p: KParam, o: KOther) {
    sink.acceptOne(p)
    sink.acceptOne(p, o)
}
";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_java(java_src);
    let (kt_file, _) = db.add_kotlin(kt_src);
    db.seal_workspace();

    let param_tid = type_id_at(db.db(), java_file, java_src, "Param {");
    let other_tid = type_id_at(db.db(), java_file, java_src, "Other {");
    let (_, java_contexts) = file_references_with_contexts(db.db(), java_file);

    let java_exact = TextRange::at(
        offset_of(java_src, "acceptOne(p);") + TextSize::from(10),
        TextSize::from(1),
    );
    let java_extra = TextRange::at(
        offset_of(java_src, "acceptOne(p, o);") + TextSize::from(13),
        TextSize::from(1),
    );
    let var_first = TextRange::at(
        offset_of(java_src, "acceptMany(o, p, p);") + TextSize::from(11),
        TextSize::from(1),
    );
    let var_0 = TextRange::at(
        offset_of(java_src, "acceptMany(o, p, p);") + TextSize::from(14),
        TextSize::from(1),
    );
    let var_1 = TextRange::at(
        offset_of(java_src, "acceptMany(o, p, p);") + TextSize::from(17),
        TextSize::from(1),
    );

    assert_eq!(
        java_contexts.get(&java_exact),
        Some(&UsageContext {
            receiver: None,
            expected: Some(param_tid),
        })
    );
    assert!(!java_contexts.contains_key(&java_extra));
    assert_eq!(
        java_contexts.get(&var_first),
        Some(&UsageContext {
            receiver: None,
            expected: Some(other_tid),
        })
    );
    assert_eq!(
        java_contexts.get(&var_0),
        Some(&UsageContext {
            receiver: None,
            expected: Some(param_tid),
        })
    );
    assert_eq!(
        java_contexts.get(&var_1),
        Some(&UsageContext {
            receiver: None,
            expected: Some(param_tid),
        })
    );

    let kparam_tid = type_id_at(db.db(), kt_file, kt_src, "KParam\n");
    let (_, kt_contexts) = file_references_with_contexts(db.db(), kt_file);

    let kt_exact = TextRange::at(
        offset_of(kt_src, "acceptOne(p)\n") + TextSize::from(10),
        TextSize::from(1),
    );
    let kt_extra = TextRange::at(
        offset_of(kt_src, "acceptOne(p, o)") + TextSize::from(13),
        TextSize::from(1),
    );

    assert_eq!(
        kt_contexts.get(&kt_exact),
        Some(&UsageContext {
            receiver: None,
            expected: Some(kparam_tid),
        })
    );
    assert!(!kt_contexts.contains_key(&kt_extra));
}

#[test]
fn explicit_supertype_local_declaration_records_declared_supertype() {
    let java_src = "\
class Base {}
class Sub extends Base {}
class Holder {
    void run(Sub sub) {
        Base b = sub;
    }
}
";
    let kt_src = "\
open class KBase
class KSub : KBase()
fun run(sub: KSub) {
    val b: KBase = sub
}
";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_java(java_src);
    let (kt_file, _) = db.add_kotlin(kt_src);
    db.seal_workspace();

    let base_tid = type_id_at(db.db(), java_file, java_src, "Base {");
    let sub_tid = type_id_at(db.db(), java_file, java_src, "Sub extends");
    assert_ne!(base_tid, sub_tid);

    let (_, java_contexts) = file_references_with_contexts(db.db(), java_file);
    let java_init = TextRange::at(
        offset_of(java_src, "Base b = sub;") + TextSize::from(9),
        TextSize::from(3),
    );
    assert_eq!(
        java_contexts.get(&java_init),
        Some(&UsageContext {
            receiver: None,
            expected: Some(base_tid),
        })
    );

    let kbase_tid = type_id_at(db.db(), kt_file, kt_src, "KBase\n");
    let ksub_tid = type_id_at(db.db(), kt_file, kt_src, "KSub :");
    assert_ne!(kbase_tid, ksub_tid);

    let (_, kt_contexts) = file_references_with_contexts(db.db(), kt_file);
    let kt_init = TextRange::at(
        offset_of(kt_src, "val b: KBase = sub") + TextSize::from(15),
        TextSize::from(3),
    );
    assert_eq!(
        kt_contexts.get(&kt_init),
        Some(&UsageContext {
            receiver: None,
            expected: Some(kbase_tid),
        })
    );
}

#[test]
fn java8_nested_class_named_var_records_expected_class_without_import() {
    let src = "\
class Outer {
    static class var {}
    static class SubVar extends var {}
    void run(SubVar sub) {
        var local = sub;
    }
}
";
    let (mut db, file) = TestDb::single_java(src);
    set_java_version(&mut db, JavaVersion(8));
    db.seal_workspace();

    let var_tid = type_id_at(db.db(), file, src, "var {}");
    let sub_tid = type_id_at(db.db(), file, src, "SubVar extends");
    assert_ne!(var_tid, sub_tid);

    let (_, contexts) = file_references_with_contexts(db.db(), file);
    let init = TextRange::at(
        offset_of(src, "var local = sub;") + TextSize::from(12),
        TextSize::from(3),
    );
    assert_eq!(
        contexts.get(&init),
        Some(&UsageContext {
            receiver: None,
            expected: Some(var_tid),
        })
    );
}

#[test]
fn java10_plus_var_is_lvti_independently_of_visible_types_and_multi_declarators() {
    let src = "\
class Base {}
class Sub extends Base {}
class Holder {
    static class var {}
    void run(Sub sub, Sub[] subs) {
        var inferred = sub;
        var first = sub, second[] = subs;
    }
}
";
    for version in [JavaVersion(10), JavaVersion(11), JavaVersion::V21] {
        let (mut db, file) = TestDb::single_java(src);
        set_java_version(&mut db, version);
        db.seal_workspace();

        let (_, contexts) = file_references_with_contexts(db.db(), file);
        let inferred_init = TextRange::at(
            offset_of(src, "var inferred = sub;") + TextSize::from(15),
            TextSize::from(3),
        );
        let first_init = TextRange::at(
            offset_of(src, "var first = sub, second[] = subs;") + TextSize::from(12),
            TextSize::from(3),
        );
        let second_init = TextRange::at(
            offset_of(src, "var first = sub, second[] = subs;") + TextSize::from(28),
            TextSize::from(4),
        );
        assert!(
            !contexts.contains_key(&inferred_init),
            "expected no expected class on Java {version:?} LVTI local"
        );
        assert!(
            !contexts.contains_key(&first_init),
            "expected no expected class on first declarator of Java {version:?} var"
        );
        assert!(
            !contexts.contains_key(&second_init),
            "expected no expected class on later bracketed declarator of Java {version:?} var"
        );
    }
}
