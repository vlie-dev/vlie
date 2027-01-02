// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type of a Java call whose argument's type didn't resolve.

use std::sync::Arc;

use vlie_hir_queries::Expr;
use vlie_inference_bodies::TypePrinter;
use vlie_salsa::{ClasspathInput, WellKnownType};
use vlie_test_mocks::TestDb;

/// The type of each call of a method `name` in `source`, in source order, as
/// Java spells it, `None` for the error type. `None` for all of them without a
/// JDK, whose `Object` the overloads take.
fn call_types(source: &str, name: &str) -> Option<Vec<Option<String>>> {
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return None;
    };
    let _library_cache = vlie_library_index::open_stub_cache();
    let (mut db, file) = TestDb::single_java(source);
    let classpath = ClasspathInput::new(db.db(), Arc::from([jdk.clone()]));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let db = db.db();
    let printer = TypePrinter::new(db).with_kotlin_style(false);
    let types = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .flat_map(|func| {
            let body = vlie_hir_queries::function_body(db, func);
            let result = vlie_inference_bodies::inference(db, func);
            body.body
                .exprs
                .iter()
                .filter(|(_, e)| matches!(e, Expr::Call { method_name, .. } if method_name == name))
                .map(|(id, _)| {
                    let ty = result.expr_types.get(id).expect("a call has a type");
                    assert!(!ty.is_bare(db, WellKnownType::JavaLangObject), "{ty:?}");
                    (!ty.has_error(db)).then(|| printer.display_type(ty))
                })
                .collect::<Vec<_>>()
        })
        .collect();
    Some(types)
}

const RESULTS: &str = "class First {} class Second {} class Box<T> {} class Text {} class Num {}";

#[test]
fn a_call_an_unresolved_argument_leaves_open_has_the_error_type() {
    // Bare, through a class, through an instance; an array and a type
    // argument that didn't resolve; and an overload applicable only in a
    // later phase than the one the unresolved argument ends the search in.
    let source = format!(
        "{RESULTS} class C {{
            static First pick(Text t) {{ return null; }}
            static Second pick(Object t) {{ return null; }}
            static First pick(Text[] t) {{ return null; }}
            static Second pick(Object[] t) {{ return null; }}
            static First pick(Box<Text> t, Num n) {{ return null; }}
            static Second pick(Box<Num> t, Object n) {{ return null; }}
            static First pick(Text t, int i, int j) {{ return null; }}
            static Second pick(Object t, Integer i, Integer j) {{ return null; }}
            void m(C c, Missing one, Missing[] array, Box<Missing> box, Num n, boolean b, Text t) {{
                pick(one);
                C.pick(one);
                c.pick(one);
                pick(array);
                pick(box, n);
                pick(one, 1, 2);
                pick(b ? one : t);
            }}
        }}"
    );
    let Some(types) = call_types(&source, "pick") else {
        return;
    };
    assert_eq!(types, vec![None; 7]);
}

#[test]
fn a_call_an_unresolved_argument_leaves_decided_keeps_its_type() {
    // One result type whichever overload it is, one applicable overload, an
    // overload every type fits beside one no type of that shape does, and
    // an argument known to be a box of something.
    let source = format!(
        "{RESULTS} class C {{
            First same(Text t) {{ return null; }}
            First same(Num n) {{ return null; }}
            First lone(Text t) {{ return null; }}
            Second lone(Text t, Num n) {{ return null; }}
            First shape(Object o) {{ return null; }}
            Second shape(Text[] t) {{ return null; }}
            Second shape(Box<?> b) {{ return null; }}
            void m(Missing one, Box<Missing> box) {{
                same(one);
                lone(one);
                shape(box);
            }}
        }}"
    );
    for (name, result) in [("same", "First"), ("lone", "First"), ("shape", "Second")] {
        let Some(types) = call_types(&source, name) else {
            return;
        };
        assert_eq!(types, [Some(result.to_string())], "{name}");
    }
}

#[test]
fn a_resolved_argument_selects_across_phases() {
    let source = format!(
        "{RESULTS} class C {{
            First pick(Text t, int i) {{ return null; }}
            Second pick(Object t, Integer i) {{ return null; }}
            void m(Text text, Num num) {{
                pick(text, 1);
                pick(num, 1);
            }}
        }}"
    );
    let Some(types) = call_types(&source, "pick") else {
        return;
    };
    assert_eq!(
        types,
        [Some("First".to_string()), Some("Second".to_string())]
    );
}
