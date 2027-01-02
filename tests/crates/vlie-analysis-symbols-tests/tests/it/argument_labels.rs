// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_analysis_symbols::argument_labels`.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use tracing_subscriber::layer::{Context, SubscriberExt};
use vlie_analysis_symbols::argument_labels::{
    Callee, Parameters, annotation_label, call_labels, is_label, named, parameters,
};
use vlie_analysis_symbols::navigation::{declaration_symbol, file_bodies, view_of};
use vlie_declaration_index::{
    ClassViewKey, resolve_type_id, source_facade, type_decl, type_decl_in,
};
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::{DefKind, Expr, ExprId, MemberId, body_base_offset, function_body};
use vlie_inference_bodies::inference;
use vlie_item_tree::Name;
use vlie_parse_queries::SyntaxToken;
use vlie_salsa::{Db, SourceFile, TestDb, TypeId};

use crate::support::{
    full_root, nth_offset, offset_of, single_java_sealed, single_kotlin_sealed, token_at_needle,
    token_at_offset,
};

fn method_index(db: &dyn Db, owner: TypeId<'_>, name: &str) -> u32 {
    type_decl(db, owner)
        .members_by_name(db, &Name::new(name))
        .iter()
        .find(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
        .unwrap_or_else(|| panic!("method {name:?} not found"))
        .member_index
}

fn constructor_index(db: &dyn Db, owner: TypeId<'_>, param_count: usize) -> u32 {
    type_decl(db, owner)
        .members(db)
        .iter()
        .find(|m| match &m.kind {
            MemberDeclKind::Constructor { params } => params.len() == param_count,
            _ => false,
        })
        .unwrap_or_else(|| panic!("constructor with {param_count} params not found"))
        .member_index
}

fn decl_sym_at<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    source: &str,
    needle: &str,
    occurrence: usize,
) -> DefKind<'db> {
    let root = full_root(db, file);
    let token = token_at_offset(&root, nth_offset(source, needle, occurrence));
    declaration_symbol(db, file, &token)
        .unwrap_or_else(|| panic!("no declaration_symbol at {needle:?} #{occurrence}"))
}

fn call_labels_for_needle<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    source: &str,
    needle: &str,
    allow_non_call: bool,
) -> Vec<(SyntaxToken, DefKind<'db>)> {
    let start = offset_of(source, needle);
    let end = start + TextSize::try_from(needle.len()).expect("len fits");
    let target_range = TextRange::new(start, end);
    let root = full_root(db, file);
    let view = view_of(db, file);

    let mut best: Option<(TextSize, vlie_hir_queries::FunctionLoc<'db>, ExprId<'db>)> = None;
    for func in file_bodies(db, file) {
        let body = function_body(db, func);
        let base = body_base_offset(db, func);
        for (ptr, &expr) in body.source_map.expr_sources() {
            let range = ptr.file_range(base);
            if !range.contains_range(target_range) {
                continue;
            }
            let matches_kind = allow_non_call
                || matches!(
                    &body.body.exprs[expr],
                    Expr::Call { .. } | Expr::SafeCall { .. }
                );
            if matches_kind && best.as_ref().is_none_or(|(len, _, _)| range.len() < *len) {
                best = Some((range.len(), func, expr));
            }
        }
    }
    let (_, func, expr) =
        best.unwrap_or_else(|| panic!("no expression matching {needle:?} in:\n{source}"));
    let body = function_body(db, func);
    let base = body_base_offset(db, func);
    let inf = inference(db, func);
    call_labels(db, view, &body, &inf, expr, &root, base)
}

fn assert_labels<'db>(actual: &[(SyntaxToken, DefKind<'db>)], expected: &[(&str, DefKind<'db>)]) {
    assert_eq!(actual.len(), expected.len());
    for ((tok, sym), (exp_text, exp_sym)) in actual.iter().zip(expected) {
        assert_eq!(tok.text(), *exp_text);
        assert!(
            *sym == *exp_sym,
            "label {exp_text:?} resolved to wrong symbol"
        );
    }
}

#[derive(Default)]
struct ArgLabelTrace {
    counters: [AtomicUsize; 7], // [index_events, params_indexed, label_events, named, lookups, resolved, total_lookups]
}

impl ArgLabelTrace {
    fn snapshot(&self) -> [usize; 7] {
        std::array::from_fn(|i| self.counters[i].load(Ordering::Relaxed))
    }
}

struct ArgLabelLayer(Arc<ArgLabelTrace>);

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for ArgLabelLayer {
    fn on_event(&self, event: &tracing::Event<'_>, _ctx: Context<'_, S>) {
        if event.metadata().target() != "vlie_analysis_symbols::argument_labels" {
            return;
        }
        struct Visitor<'a>(&'a [AtomicUsize; 7]);
        impl tracing::field::Visit for Visitor<'_> {
            fn record_u64(&mut self, field: &tracing::field::Field, value: u64) {
                let v = usize::try_from(value).expect("usize fits");
                match field.name() {
                    "parameters_indexed" => {
                        self.0[0].fetch_add(1, Ordering::Relaxed);
                        self.0[1].store(v, Ordering::Relaxed);
                    }
                    "named_arguments" => {
                        self.0[2].fetch_add(1, Ordering::Relaxed);
                        self.0[3].store(v, Ordering::Relaxed);
                    }
                    "parameter_lookups" => {
                        self.0[4].store(v, Ordering::Relaxed);
                        self.0[6].fetch_add(v, Ordering::Relaxed);
                    }
                    "resolved" => self.0[5].store(v, Ordering::Relaxed),
                    _ => {}
                }
            }
            fn record_debug(&mut self, _: &tracing::field::Field, _: &dyn std::fmt::Debug) {}
        }
        event.record(&mut Visitor(&self.0.counters));
    }
}

#[test]
fn named_arguments_probe_each_label_once() {
    let names: Vec<String> = (0..64usize).map(|i| format!("v{i}")).collect();
    let join = |it: Vec<String>| it.join(", ");
    let params_src = join(names.iter().map(|n| format!("{n}: Int = 0")).collect());
    let args_rev = join(
        names
            .iter()
            .rev()
            .enumerate()
            .map(|(i, n)| format!("{n} = {i}"))
            .collect(),
    );
    let args_fwd = join(
        names
            .iter()
            .enumerate()
            .map(|(i, n)| format!("{n} = {i}"))
            .collect(),
    );
    let source = format!(
        "package p\n\
         fun wide({params_src}): Int = v0\n\
         fun caller(): Int = wide({args_rev})\n\
         fun secondCaller(): Int = wide({args_fwd})\n\
         fun edgeCaller(): Int {{\n\
             wide(v2 = 1, bogus = 2, v0 = 3)\n\
             return wide(v1 = 10, v0 = 20, v1 = 30)\n\
         }}\n"
    );

    let trace = Arc::new(ArgLabelTrace::default());
    let subscriber = tracing_subscriber::registry().with(ArgLabelLayer(Arc::clone(&trace)));

    tracing::subscriber::with_default(subscriber, || {
        let param_execs = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&param_execs);
        let mut db = TestDb::with_event_hook(move |event| {
            if let salsa::EventKind::WillExecute { .. } = event.kind
                && format!("{event:?}").contains("parameters")
            {
                counter.fetch_add(1, Ordering::Relaxed);
            }
        });
        let (file, _) = db.add_kotlin(&source);
        db.seal_workspace();
        let db = db.db();
        assert_eq!(param_execs.load(Ordering::Relaxed), 0);

        let rev = call_labels_for_needle(db, file, &source, &format!("wide({args_rev})"), false);
        assert_eq!(rev.len(), 64);
        assert_eq!(param_execs.load(Ordering::Relaxed), 1);
        assert_eq!(trace.snapshot(), [1, 64, 1, 64, 64, 64, 64]);

        let fwd = call_labels_for_needle(db, file, &source, &format!("wide({args_fwd})"), false);
        assert_eq!(fwd.len(), 64);
        assert_eq!(param_execs.load(Ordering::Relaxed), 1);
        assert_eq!(trace.snapshot(), [1, 64, 2, 64, 64, 64, 128]);

        let unknown =
            call_labels_for_needle(db, file, &source, "wide(v2 = 1, bogus = 2, v0 = 3)", false);
        assert_eq!(unknown.len(), 2);
        assert_eq!(trace.snapshot(), [1, 64, 3, 3, 3, 2, 131]);

        let dup =
            call_labels_for_needle(db, file, &source, "wide(v1 = 10, v0 = 20, v1 = 30)", false);
        assert_eq!(dup.len(), 3);
        assert_eq!(trace.snapshot(), [1, 64, 4, 3, 3, 3, 134]);
        assert_eq!(param_execs.load(Ordering::Relaxed), 1);

        let facade = source_facade(db, file).expect("file facade");
        let callee = Callee::new(db, facade, Some(method_index(db, facade, "wide")), false);
        let first = parameters(db, callee);
        let second = parameters(db, callee);
        assert_eq!(first.len(), names.len());
        assert!(Arc::ptr_eq(&first, &second));

        let root = full_root(db, file);
        let mut seen = FxHashSet::default();
        for name in names.iter().rev() {
            let resolved = named(&first, name).expect("parameter label must resolve");
            let decl_token = token_at_offset(&root, offset_of(&source, &format!("{name}: Int")));
            let declared_sym = declaration_symbol(db, file, &decl_token).expect("decl symbol");
            assert!(
                resolved == declared_sym && seen.insert(resolved),
                "label {name}"
            );
        }
        assert_eq!(seen.len(), names.len());
        assert!(named(&first, "`v0`") == named(&first, "v0"));
        assert!(named(&first, "`v63`") == named(&first, "v63"));
        assert!(named(&first, "v64").is_none() && named(&first, "").is_none());
        assert!(named(&first, "missing").is_none());

        for ((tok, sym), expected) in rev.iter().zip(names.iter().rev()) {
            assert_eq!(tok.text(), expected.as_str());
            assert!(Some(*sym) == named(&first, expected));
        }
        for ((tok, sym), expected) in fwd.iter().zip(names.iter()) {
            assert_eq!(tok.text(), expected.as_str());
            assert!(Some(*sym) == named(&first, expected));
        }
        assert_eq!(param_execs.load(Ordering::Relaxed), 1);
        assert_eq!(trace.snapshot()[0], 1);
    });
}

#[test]
fn callee_interning_and_accessors() {
    let source = "package p\nclass C(val a: Int) {\n    constructor(a: Int, b: Int) : this(a)\n    fun work(x: Int) {}\n}\n";
    let (db, _file) = single_kotlin_sealed(source);
    let db = db.db();
    let owner = resolve_type_id(db, "p", "C").expect("class C");
    let ctor_idx = constructor_index(db, owner, 2);
    let fn_idx = method_index(db, owner, "work");

    let primary_a = Callee::new(db, owner, None, true);
    let primary_b = Callee::new(db, owner, None, true);
    let secondary = Callee::new(db, owner, Some(ctor_idx), true);
    let method = Callee::new(db, owner, Some(fn_idx), false);

    assert_eq!(primary_a, primary_b);
    assert_ne!(primary_a, secondary);
    assert_ne!(secondary, method);
    assert!(parameters(db, primary_a).contains_key("a"));
    assert!(parameters(db, secondary).contains_key("b"));
    assert!(parameters(db, method).contains_key("x"));
}

#[test]
fn parameters_kotlin_primary_and_secondary_constructors() {
    let source = r#"
package p
class Record(val id: Int, var title: String, raw: Int) {
    val bodyOnly: Int = raw
    constructor(label: String, count: Int) : this(count, label, 0)
}
"#;
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();
    let owner = resolve_type_id(db, "p", "Record").expect("Record");

    let via_type = parameters(db, Callee::new(db, owner, None, true));
    let via_ctor = parameters(
        db,
        Callee::new(db, owner, Some(constructor_index(db, owner, 3)), true),
    );
    let sec_params = parameters(
        db,
        Callee::new(db, owner, Some(constructor_index(db, owner, 2)), true),
    );

    assert_eq!(via_type.len(), 3);
    assert_eq!(via_type.len(), via_ctor.len());
    assert!(named(&via_type, "bodyOnly").is_none());
    assert!(named(&via_type, "label").is_none());

    let id_sym = decl_sym_at(db, file, source, "id", 0);
    let title_sym = decl_sym_at(db, file, source, "title", 0);
    let raw_sym = decl_sym_at(db, file, source, "raw", 0);
    assert!(matches!(id_sym, DefKind::Property(_)));
    assert!(matches!(title_sym, DefKind::Property(_)));
    assert!(matches!(raw_sym, DefKind::Local { .. }));

    for table in [&via_type, &via_ctor] {
        assert!(named(table, "id") == Some(id_sym));
        assert!(named(table, "title") == Some(title_sym));
        assert!(named(table, "raw") == Some(raw_sym));
    }

    assert_eq!(sec_params.len(), 2);
    assert!(named(&sec_params, "id").is_none());
    let label_sym = decl_sym_at(db, file, source, "label", 0);
    let count_sym = decl_sym_at(db, file, source, "count", 0);
    assert!(matches!(label_sym, DefKind::Local { .. }));
    assert!(matches!(count_sym, DefKind::Local { .. }));
    assert!(named(&sec_params, "label") == Some(label_sym));
    assert!(named(&sec_params, "count") == Some(count_sym));
}

#[test]
fn parameters_kotlin_member_top_level_and_extension_functions() {
    let source = r#"
package p
fun topFn(alpha: Int, beta: String) {}
fun String.pad(width: Int, fill: Char) {}
fun empty() {}
class Service {
    fun run(timeout: Long, retry: Boolean) {}
}
"#;
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();
    let facade = source_facade(db, file).expect("facade");
    let svc = resolve_type_id(db, "p", "Service").expect("Service");

    let top = parameters(
        db,
        Callee::new(db, facade, Some(method_index(db, facade, "topFn")), false),
    );
    assert_eq!(top.len(), 2);
    assert!(named(&top, "alpha") == Some(decl_sym_at(db, file, source, "alpha", 0)));
    assert!(named(&top, "beta") == Some(decl_sym_at(db, file, source, "beta", 0)));

    let ext = parameters(
        db,
        Callee::new(db, facade, Some(method_index(db, facade, "pad")), false),
    );
    assert_eq!(ext.len(), 2);
    assert!(named(&ext, "width") == Some(decl_sym_at(db, file, source, "width", 0)));
    assert!(named(&ext, "fill") == Some(decl_sym_at(db, file, source, "fill", 0)));
    assert!(named(&ext, "String").is_none());

    assert!(
        parameters(
            db,
            Callee::new(db, facade, Some(method_index(db, facade, "empty")), false)
        )
        .is_empty()
    );

    let run = parameters(
        db,
        Callee::new(db, svc, Some(method_index(db, svc, "run")), false),
    );
    assert_eq!(run.len(), 2);
    assert!(named(&run, "timeout") == Some(decl_sym_at(db, file, source, "timeout", 0)));
    assert!(named(&run, "retry") == Some(decl_sym_at(db, file, source, "retry", 0)));
}

#[test]
fn parameters_and_call_labels_for_data_class_copy() {
    let source = r#"
package p
data class Point(val x: Int, val y: Int, var tag: String)
fun clonePoint(p: Point): Point = p.copy(tag = "next", x = 4)
"#;
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();
    let point = resolve_type_id(db, "p", "Point").expect("Point");
    let primary_params = parameters(db, Callee::new(db, point, None, true));
    let copy_params = parameters(
        db,
        Callee::new(db, point, Some(method_index(db, point, "copy")), false),
    );

    assert_eq!(copy_params.len(), 3);
    for label in ["x", "y", "tag"] {
        let sym = named(&copy_params, label).expect("copy parameter");
        assert!(matches!(sym, DefKind::Property(_)));
        assert!(Some(sym) == named(&primary_params, label));
    }

    let resolved =
        call_labels_for_needle(db, file, source, r#"p.copy(tag = "next", x = 4)"#, false);
    assert_labels(
        &resolved,
        &[
            ("tag", named(&primary_params, "tag").unwrap()),
            ("x", named(&primary_params, "x").unwrap()),
        ],
    );
}

#[test]
fn parameters_duplicate_name_recovery_keeps_first_declaration() {
    let source = r#"
package p
fun dup(x: Int, x: String, y: Int) {}
class DupClass(val k: Int, val k: String)
"#;
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();
    let facade = source_facade(db, file).expect("facade");
    let dup_params = parameters(
        db,
        Callee::new(db, facade, Some(method_index(db, facade, "dup")), false),
    );

    assert_eq!(dup_params.len(), 2);
    let first_x = decl_sym_at(db, file, source, "x:", 0);
    let second_x = decl_sym_at(db, file, source, "x:", 1);
    assert!(first_x != second_x);
    assert!(named(&dup_params, "x") == Some(first_x));
    assert!(named(&dup_params, "y") == Some(decl_sym_at(db, file, source, "y:", 0)));

    let dup_class = resolve_type_id(db, "p", "DupClass").expect("DupClass");
    let class_params = parameters(db, Callee::new(db, dup_class, None, true));
    assert_eq!(class_params.len(), 1);
    assert!(named(&class_params, "k") == Some(decl_sym_at(db, file, source, "k:", 0)));
}

#[test]
fn parameters_backticked_names_empty_table_and_java_callee() {
    let kt_src = "package p\nfun escaped(`class`: Int, `when`: String) {}\n";
    let (kt_db, kt_file) = single_kotlin_sealed(kt_src);
    let db = kt_db.db();
    let facade = source_facade(db, kt_file).expect("facade");
    let esc = parameters(
        db,
        Callee::new(db, facade, Some(method_index(db, facade, "escaped")), false),
    );
    assert_eq!(esc.len(), 2);
    assert!(esc.contains_key(&SmolStr::new("class")));
    let class_sym = decl_sym_at(db, kt_file, kt_src, "`class`", 0);
    let when_sym = decl_sym_at(db, kt_file, kt_src, "`when`", 0);
    assert!(named(&esc, "class") == Some(class_sym));
    assert!(named(&esc, "`class`") == Some(class_sym));
    assert!(named(&esc, "when") == Some(when_sym));
    assert!(named(&esc, "`when`") == Some(when_sym));

    assert!(named(&Parameters::default(), "class").is_none());
    assert!(parameters(db, Callee::new(db, facade, Some(999), false)).is_empty());

    let java_src = "package p;\npublic class JBox { public JBox(int s) {} public void put(int x, String y) {} }\n";
    let (java_db, _java_file) = single_java_sealed(java_src);
    let jdb = java_db.db();
    let jbox = resolve_type_id(jdb, "p", "JBox").expect("JBox");
    assert!(parameters(jdb, Callee::new(jdb, jbox, None, true)).is_empty());
    assert!(
        parameters(
            jdb,
            Callee::new(jdb, jbox, Some(constructor_index(jdb, jbox, 1)), true)
        )
        .is_empty()
    );
    assert!(
        parameters(
            jdb,
            Callee::new(jdb, jbox, Some(method_index(jdb, jbox, "put")), false)
        )
        .is_empty()
    );
}

#[test]
fn parameters_incremental_body_edit_preserves_and_param_edit_updates() {
    let initial =
        "package p\nfun compute(first: Int, second: Int): Int {\n    return first + second\n}\n";
    let body_edited = "package p\nfun compute(first: Int, second: Int): Int {\n    return first * second + 1\n}\n";
    let param_edited =
        "package p\nfun compute(lhs: Int, rhs: Int): Int {\n    return lhs * rhs + 1\n}\n";

    let (mut db, file) = single_kotlin_sealed(initial);
    let before_names: Vec<smol_str::SmolStr> = {
        let facade = source_facade(db.db(), file).expect("facade");
        let callee = Callee::new(
            db.db(),
            facade,
            Some(method_index(db.db(), facade, "compute")),
            false,
        );
        let before = parameters(db.db(), callee);
        assert_eq!(before.len(), 2);
        assert!(named(&before, "first").is_some());
        assert!(named(&before, "second").is_some());
        let mut keys: Vec<_> = before.keys().cloned().collect();
        keys.sort();
        keys
    };

    db.set_file_text(file, body_edited);
    {
        let facade = source_facade(db.db(), file).expect("facade");
        let callee = Callee::new(
            db.db(),
            facade,
            Some(method_index(db.db(), facade, "compute")),
            false,
        );
        let after_body = parameters(db.db(), callee);
        let mut keys: Vec<_> = after_body.keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, before_names);
    }

    db.set_file_text(file, param_edited);
    let facade = source_facade(db.db(), file).expect("facade");
    let callee = Callee::new(
        db.db(),
        facade,
        Some(method_index(db.db(), facade, "compute")),
        false,
    );
    let after_param = parameters(db.db(), callee);
    assert_eq!(after_param.len(), 2);
    assert!(named(&after_param, "first").is_none());
    assert!(named(&after_param, "second").is_none());
    assert!(named(&after_param, "lhs").is_some());
    assert!(named(&after_param, "rhs").is_some());
}

#[test]
fn call_labels_regular_safe_constructor_mixed_and_empty_cases() {
    let source = r#"
package p
class Box(val width: Int, val height: Int)
class Calc {
    fun add(left: Int, right: Int): Int = left + right
    fun mix(first: Int, second: Int, third: Int): Int = first + second + third
}
fun test(calc: Calc, maybe: Calc?) {
    val a = calc.add(right = 2, left = 1)
    val b = maybe?.add(right = 4, left = 3)
    val c = Box(height = 10, width = 20)
    val d = calc.mix(1, 2, third = 3)
    val e = calc.add(5, 6)
    val f = 1 + 2
}
"#;
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    let calc_tid = resolve_type_id(db, "p", "Calc").expect("Calc");
    let box_tid = resolve_type_id(db, "p", "Box").expect("Box");
    let add = parameters(
        db,
        Callee::new(db, calc_tid, Some(method_index(db, calc_tid, "add")), false),
    );
    let mix = parameters(
        db,
        Callee::new(db, calc_tid, Some(method_index(db, calc_tid, "mix")), false),
    );
    let box_p = parameters(db, Callee::new(db, box_tid, None, true));

    let add_expected = [
        ("right", named(&add, "right").unwrap()),
        ("left", named(&add, "left").unwrap()),
    ];
    assert_labels(
        &call_labels_for_needle(db, file, source, "calc.add(right = 2, left = 1)", false),
        &add_expected,
    );
    assert_labels(
        &call_labels_for_needle(db, file, source, "maybe?.add(right = 4, left = 3)", false),
        &add_expected,
    );
    assert_labels(
        &call_labels_for_needle(db, file, source, "Box(height = 10, width = 20)", false),
        &[
            ("height", named(&box_p, "height").unwrap()),
            ("width", named(&box_p, "width").unwrap()),
        ],
    );
    assert_labels(
        &call_labels_for_needle(db, file, source, "calc.mix(1, 2, third = 3)", false),
        &[("third", named(&mix, "third").unwrap())],
    );
    assert!(call_labels_for_needle(db, file, source, "calc.add(5, 6)", false).is_empty());
    assert!(call_labels_for_needle(db, file, source, "1 + 2", true).is_empty());
}

#[test]
fn call_labels_secondary_constructor_this_and_super_delegation() {
    let source = r#"
package p
open class Base(val head: Int, val tail: String)
class Sub : Base {
    constructor(a: Int) : super(tail = "s", head = a)
    constructor() : this(a = 7)
}
"#;
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    let base_tid = resolve_type_id(db, "p", "Base").expect("Base");
    let sub_tid = resolve_type_id(db, "p", "Sub").expect("Sub");
    let base_p = parameters(db, Callee::new(db, base_tid, None, true));
    let sub_p = parameters(
        db,
        Callee::new(db, sub_tid, Some(constructor_index(db, sub_tid, 1)), true),
    );

    assert_labels(
        &call_labels_for_needle(db, file, source, r#"super(tail = "s", head = a)"#, false),
        &[
            ("tail", named(&base_p, "tail").unwrap()),
            ("head", named(&base_p, "head").unwrap()),
        ],
    );
    assert_labels(
        &call_labels_for_needle(db, file, source, "this(a = 7)", false),
        &[("a", named(&sub_p, "a").unwrap())],
    );
}

#[test]
fn call_labels_local_function_backticked_and_unknown_args() {
    let source = r#"
package p
fun kw(`type`: Int, `object`: Int): Int = `type` + `object`
fun single(good: Int): Int = good
fun driver() {
    fun local(alpha: Int, beta: String): Int = alpha
    local(beta = "hi", alpha = 1)
    kw(`object` = 2, `type` = 1)
    single(good = 1, bogus = 2)
}
"#;
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    assert_labels(
        &call_labels_for_needle(db, file, source, r#"local(beta = "hi", alpha = 1)"#, false),
        &[
            ("beta", decl_sym_at(db, file, source, "beta:", 0)),
            ("alpha", decl_sym_at(db, file, source, "alpha:", 0)),
        ],
    );

    let facade = source_facade(db, file).expect("facade");
    let kw_p = parameters(
        db,
        Callee::new(db, facade, Some(method_index(db, facade, "kw")), false),
    );
    assert_labels(
        &call_labels_for_needle(db, file, source, "kw(`object` = 2, `type` = 1)", false),
        &[
            ("`object`", named(&kw_p, "object").unwrap()),
            ("`type`", named(&kw_p, "type").unwrap()),
        ],
    );

    let unknown = call_labels_for_needle(db, file, source, "single(good = 1, bogus = 2)", false);
    assert!(unknown.iter().all(|(tok, _)| tok.text() != "bogus"));
}

#[test]
fn annotation_label_kotlin_annotation_class_and_negative_cases() {
    let source = r#"
package p
const val DEFAULT_TAG = "def"
annotation class Tag(val name: String, val priority: Int, val `class`: String)
fun helper(name: String) {}
@Tag(priority = 3, name = DEFAULT_TAG, `class` = "c")
class Marked
@Tag("pos", 1, "c")
class Positional
@Tag(unknown = 1)
class UnknownArg
fun caller() { helper(name = "call") }
"#;
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();
    let tag_tid = resolve_type_id(db, "p", "Tag").expect("Tag");
    let tag_p = parameters(db, Callee::new(db, tag_tid, None, true));

    for (needle, param) in [
        ("priority = 3", "priority"),
        ("name = DEFAULT_TAG", "name"),
        (r#"`class` = "c""#, "class"),
    ] {
        let tok = token_at_needle(db, file, source, needle);
        assert!(annotation_label(db, file, &tok) == named(&tag_p, param));
    }

    for negative in [
        "DEFAULT_TAG,",
        r#""pos""#,
        "unknown = 1",
        r#"name = "call""#,
    ] {
        let tok = token_at_needle(db, file, source, negative);
        assert!(annotation_label(db, file, &tok).is_none(), "{negative}");
    }
}

#[test]
fn annotation_label_java_annotation_elements_from_kotlin() {
    let java_src =
        "package p;\npublic @interface JMark { String label(); int weight() default 0; }\n";
    let kt_src = "package p\n@JMark(weight = 5, label = \"ok\")\nclass Target\n@JMark(missing = 1)\nclass Bad\n";
    let mut db = TestDb::new();
    let (_java_file, _) = db.add_java(java_src);
    let (kt_file, _) = db.add_kotlin(kt_src);
    db.seal_workspace();
    let db = db.db();

    let jmark = resolve_type_id(db, "p", "JMark").expect("JMark");
    let decl = type_decl_in(db, ClassViewKey::POOL, jmark);
    let elem = |name: &str| {
        decl.members_by_name(db, &Name::new(name))
            .iter()
            .find(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
            .expect("annotation element")
            .member_index
    };

    for (needle, name) in [("weight = 5", "weight"), (r#"label = "ok""#, "label")] {
        let tok = token_at_needle(db, kt_file, kt_src, needle);
        assert!(
            annotation_label(db, kt_file, &tok)
                == Some(DefKind::Function(MemberId::new(jmark, elem(name))))
        );
    }
    assert!(
        annotation_label(
            db,
            kt_file,
            &token_at_needle(db, kt_file, kt_src, "missing = 1")
        )
        .is_none()
    );
}

#[test]
fn is_label_distinguishes_labels_from_values_positional_and_identifiers() {
    let source = r#"
package p
annotation class Meta(val key: Int)
fun take(alpha: Int, `val`: Int) {}
@Meta(key = 1)
fun use(arg: Int) {
    val local = arg
    take(alpha = local, `val` = arg)
    take(local, arg)
}
"#;
    let (db, file) = single_kotlin_sealed(source);
    let root = full_root(db.db(), file);

    for needle in ["key = 1", "alpha = local", "`val` = arg"] {
        assert!(
            is_label(&token_at_offset(&root, offset_of(source, needle))),
            "{needle}"
        );
    }
    for needle in [
        "local, `val`",
        "arg)",
        "local, arg)",
        "alpha: Int",
        "local = arg",
        "take(alpha",
        "Meta(key",
        "use(arg",
    ] {
        assert!(
            !is_label(&token_at_offset(&root, offset_of(source, needle))),
            "{needle}"
        );
    }
    assert!(!is_label(&token_at_offset(
        &root,
        nth_offset(source, "arg)", 1)
    )));
}
