// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type parameters that bound one another.

use std::fmt::Write as _;

use vlie_analysis_declarations_kotlin::semantic::generics::KotlinTypeParamBoundErrorsCheck;
use vlie_diagnostics::DiagnosticKind::{
    KBoundedByTypeParameterWithAdditionalBounds as Additional, KCyclicUpperBound as Cyclic,
};

use crate::marked::Fixture;

#[test]
fn only_the_parameters_on_a_bound_cycle_are_reported() {
    Fixture::new(|| Box::new(KotlinTypeParamBoundErrorsCheck)).reports(
        "class Chain<A : B, B : C, «C» : D, «D» : C>",
        &[(Cyclic, &["C", "D"]), (Cyclic, &["D", "C"])],
    );
}

/// The parameters kotlinc 2.5.0 reports as cyclic for each function of
/// [`every_graph`], in its order: `A` is 1, `B` is 2 and `C` is 4.
const VERDICTS: &str = "\
00040404440004040444222626266600646466462226262666006464664622262626662266666666\
00646466462266666666111515155511151515553337373777117575775733373737771175757757\
33373737773377777777117575775733777777770004040444333737377722262626660764777676\
33373737773777777777333737377727667776763777777777276677767605045554540574757757\
27267776760564757656277677777705747577572776777777276677767605747577572766777676\
11151515553337373777333737377717757777773337373777377777777733373737773777777777\
37777777773777777777151555555515757577573737777777157575775737777777771575757757\
37777777773777777777157575775737777777771115151555333737377733373737771775777777\
33373737773777777777333737377737777777773777777777377777777705045554543737777777\
27267776760764777676373777777737777777773737777777276677767637777777772766777676\
15155555551575757757373777777715757577573777777777157575775737777777773777777777\
15757577573777777777050455545437777777772726777676056475765637777777773777777777\
3777777777276677767637777777772766777676";

/// A function for every way to bound `A`, `B` and `C` by up to two of the
/// three each, a line each. The bounds of `C` change first, and a parameter
/// has none, then one, then two in either order.
fn every_graph() -> String {
    let bounds = ["", "A", "B", "C", "AB", "AC", "BA", "BC", "CA", "CB"];
    let mut text = String::new();
    for (a, b, c) in bounds
        .iter()
        .flat_map(|a| bounds.iter().map(move |b| (a, b)))
        .flat_map(|(a, b)| bounds.iter().map(move |c| (a, b, c)))
    {
        let constraints: Vec<_> = [("A", a), ("B", b), ("C", c)]
            .iter()
            .flat_map(|(param, bounds)| {
                bounds
                    .chars()
                    .map(move |bound| format!("{param} : {bound}"))
            })
            .collect();
        let clause = if constraints.is_empty() { "" } else { "where " };
        writeln!(
            text,
            "fun <A, B, C> f() {clause}{} {{}}",
            constraints.join(", ")
        )
        .unwrap();
    }
    text
}

#[test]
fn every_graph_of_three_parameters_has_the_verdict_of_kotlinc() {
    let text = every_graph();
    let all = Fixture::new(|| Box::new(KotlinTypeParamBoundErrorsCheck));
    let mut found = vec![0; VERDICTS.len()];
    for (line, kind, name) in all.kinds(&text) {
        if kind == Cyclic {
            found[line] += ["A", "B", "C"]
                .iter()
                .position(|p| *p == name)
                .map_or(8, |bit| 1 << bit);
        } else {
            assert_eq!(kind, Additional, "{line}: {name}");
        }
    }
    let lines = text.lines().zip(VERDICTS.bytes().zip(found));
    for (function, (expected, found)) in lines {
        assert_eq!(found, usize::from(expected - b'0'), "{function}");
    }
}
