// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An arity-ladder counter test holding `parameterized_supertypes` calls per
//! generic call site constant across generic arities (`REQ-7415`) and bounded
//! relative to subtype checks (`REQ-7416`).
//!
//! Work counters are process-wide atomics, so this file runs as its own test
//! binary with a single test function so no concurrent test mutates the
//! counters mid-measurement.

use vlie_test_support as _;

use std::fmt::Write as _;

use vlie_inference_bodies::type_diagnostics;
use vlie_inference_interface::counters::snapshot;
use vlie_runtime::counters::{WorkCount, delta};
use vlie_salsa::TestDb;

const ARITIES: [usize; 4] = [1, 2, 4, 8];

/// Number of generic call sites emitted per arity rung (kept identical across
/// every rung so arity is the only variable).
const CALL_ROUNDS: usize = 6;

fn count_of(counts: &[WorkCount], name: &str) -> u64 {
    counts
        .iter()
        .find(|entry| entry.name == name)
        .unwrap_or_else(|| panic!("missing counter `{name}` in {counts:?}"))
        .value
}

fn generate_ladder_source(arity: usize) -> String {
    let mut src = String::new();
    let t_params: String = (1..=arity)
        .map(|i| format!("T{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let u_params: String = (1..=arity)
        .map(|i| format!("U{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let ctor_params: String = (1..=arity)
        .map(|i| format!("T{i} a{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let fn_params: String = (1..=arity)
        .map(|i| format!("T{i} p{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let fields_list: String = (1..=arity)
        .map(|i| format!("this.f{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let lambda_params: String = (1..=arity)
        .map(|i| format!("x{i}"))
        .collect::<Vec<_>>()
        .join(", ");

    let _ = writeln!(src, "package ladder;");
    let _ = writeln!(src, "interface Base {{}}");
    let _ = writeln!(src, "class A implements Base {{}}");
    let _ = writeln!(src, "class B extends A {{}}");
    let _ = writeln!(
        src,
        "class Box<V> {{ final V value; Box(V value) {{ this.value = value; }} }}"
    );
    let _ = writeln!(src, "interface Tuple {{}}");
    let _ = writeln!(
        src,
        "interface Function{arity}<{t_params}, R> {{ R apply({fn_params}); }}"
    );
    let _ = writeln!(src, "class Tuple{arity}<{t_params}> implements Tuple {{");
    for i in 1..=arity {
        let _ = writeln!(src, "    final T{i} f{i};");
    }
    let _ = writeln!(src, "    Tuple{arity}({ctor_params}) {{");
    for i in 1..=arity {
        let _ = writeln!(src, "        this.f{i} = a{i};");
    }
    let _ = writeln!(src, "    }}");
    let _ = writeln!(
        src,
        "    <{u_params}> Tuple{arity}<{u_params}> map(Function{arity}<{t_params}, Tuple{arity}<{u_params}>> fn) {{"
    );
    let _ = writeln!(src, "        return fn.apply({fields_list});");
    let _ = writeln!(src, "    }}");
    let _ = writeln!(src, "}}");

    let _ = writeln!(src, "class Harness {{");
    let _ = writeln!(src, "    <V> Box<V> wrap(V v) {{ return new Box<>(v); }}");
    let _ = writeln!(
        src,
        "    <{t_params}> Tuple{arity}<{t_params}> of({ctor_params}) {{ return new Tuple{arity}<>({args}); }}",
        args = (1..=arity)
            .map(|i| format!("a{i}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let _ = writeln!(
        src,
        "    <{t_params}> Tuple{arity}<{t_params}> id(Tuple{arity}<{t_params}> t) {{ return t; }}"
    );
    let _ = writeln!(src, "    void consume(Tuple t) {{}}");
    let _ = writeln!(src, "    void consumeBox(Box<? extends Tuple> b) {{}}");
    let _ = writeln!(src, "    void consumeBase(Base b) {{}}");
    let _ = writeln!(src, "    void exercise(A a, B b) {{");
    let args_a: String = (0..arity)
        .map(|i| if i % 2 == 0 { "a" } else { "b" })
        .collect::<Vec<_>>()
        .join(", ");
    let args_b: String = (0..arity)
        .map(|i| if i % 2 == 0 { "b" } else { "a" })
        .collect::<Vec<_>>()
        .join(", ");
    let lambda_args_rot: String = (0..arity)
        .map(|i| format!("x{}", (i + 1) % arity + 1))
        .collect::<Vec<_>>()
        .join(", ");
    for round in 0..CALL_ROUNDS {
        let seed = if round % 2 == 0 { &args_a } else { &args_b };
        let _ = writeln!(src, "        var t{round} = of({seed});");
        let _ = writeln!(src, "        var u{round} = id(t{round});");
        let _ = writeln!(
            src,
            "        var m{round} = u{round}.map(({lambda_params}) -> of({lambda_args_rot}));"
        );
        let _ = writeln!(src, "        var w{round} = wrap(m{round});");
        let _ = writeln!(src, "        consume(m{round});");
        let _ = writeln!(src, "        consumeBox(w{round});");
        let _ = writeln!(src, "        consumeBase(m{round}.f1);");
    }
    let _ = writeln!(src, "    }}");
    let _ = writeln!(src, "}}");
    src
}

#[test]
fn parameterized_supertypes_per_generic_call_site_stays_constant_across_arity_ladder() {
    struct Rung {
        arity: usize,
        generic_calls: u64,
        supertypes: u64,
        subtype_checks: u64,
        supertypes_per_call: f64,
        supertypes_per_subtype: f64,
    }

    let mut rungs = Vec::with_capacity(ARITIES.len());
    for arity in ARITIES {
        let source = generate_ladder_source(arity);
        let (mut db, file) = TestDb::single_java(&source);
        db.seal_workspace();

        let before = snapshot();
        let diagnostics = type_diagnostics(db.db(), file);
        let after = snapshot();

        assert!(
            diagnostics.is_empty(),
            "arity {arity} ladder source should type-check cleanly, got {diagnostics:?}"
        );

        let diff = delta(&before, &after);
        let generic_calls = count_of(&diff, "generic_call_sites");
        let supertypes = count_of(&diff, "parameterized_supertypes");
        let subtype_checks = count_of(&diff, "subtype_checks");

        assert!(
            generic_calls >= (CALL_ROUNDS as u64) * 3,
            "arity {arity} expected generic call sites, got {generic_calls}"
        );
        assert!(
            subtype_checks > 0,
            "arity {arity} expected subtype checks, got 0"
        );

        let supertypes_per_call = supertypes as f64 / generic_calls as f64;
        let supertypes_per_subtype = supertypes as f64 / subtype_checks as f64;

        rungs.push(Rung {
            arity,
            generic_calls,
            supertypes,
            subtype_checks,
            supertypes_per_call,
            supertypes_per_subtype,
        });
    }

    for rung in &rungs {
        eprintln!(
            "arity={}: generic_call_sites={} parameterized_supertypes={} subtype_checks={} per_call={:.6} per_subtype={:.6}",
            rung.arity,
            rung.generic_calls,
            rung.supertypes,
            rung.subtype_checks,
            rung.supertypes_per_call,
            rung.supertypes_per_subtype,
        );
    }

    // REQ-7415: `parameterized_supertypes / generic_call_sites` must not grow
    // with arity across the 1 -> 2 -> 4 -> 8 ladder.
    let first_per_call = rungs[0].supertypes_per_call;
    for pair in rungs.windows(2) {
        let prev = &pair[0];
        let next = &pair[1];
        assert!(
            next.supertypes_per_call <= prev.supertypes_per_call,
            "REQ-7415 violated: parameterized_supertypes/generic_call_sites grew from arity {} ({:.6}, {}/{}) to arity {} ({:.6}, {}/{})",
            prev.arity,
            prev.supertypes_per_call,
            prev.supertypes,
            prev.generic_calls,
            next.arity,
            next.supertypes_per_call,
            next.supertypes,
            next.generic_calls,
        );
    }
    let last = rungs.last().expect("non-empty ladder");
    assert!(
        last.supertypes_per_call <= first_per_call,
        "REQ-7415 violated: arity {} ratio {:.6} exceeded arity {} ratio {:.6}",
        last.arity,
        last.supertypes_per_call,
        rungs[0].arity,
        first_per_call,
    );

    // REQ-7416: `parameterized_supertypes / subtype_checks` stays at or below 1.0.
    for rung in &rungs {
        assert!(
            rung.supertypes_per_subtype <= 1.0,
            "REQ-7416 violated at arity {}: parameterized_supertypes/subtype_checks = {:.3} ({}/{})",
            rung.arity,
            rung.supertypes_per_subtype,
            rung.supertypes,
            rung.subtype_checks,
        );
    }
}
