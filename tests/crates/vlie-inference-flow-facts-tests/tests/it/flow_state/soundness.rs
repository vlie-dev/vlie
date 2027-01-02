// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The facts of generated programs, checked against every run they can have.
//!
//! A program has variables for an object, which is null or not, and for a
//! Boolean, so a set of 32 states describes all runs at a point exactly.

use rustc_hash::FxHashSet;
use smallvec::SmallVec;
use vlie_inference_flow_facts::{
    InferenceFlow, LoopJump, NarrowTarget, Narrowing, VariableImplications,
};
use vlie_salsa::TestDb;

use crate::support::{binding, expr, flow, known, local};

/// The variables 0 to 2 hold objects, and 3 and 4 Booleans. A bit of a state
/// tells that the object isn't null or that the Boolean is true.
const OBJECTS: u32 = 3;
const VARIABLES: u32 = 5;
const ALL_STATES: u32 = u32::MAX;

#[derive(Clone, Debug)]
enum Statement {
    /// `a = f()`
    Write(u32),
    /// `a = b`
    Copy(u32, u32),
    /// `flag = a != null`
    Test(u32, u32),
    /// `if (a == null) return`
    Require(u32),
    /// `if (flag != holds) return`
    RequireFlag(u32, bool),
    /// `if (a != null) { .. } else { .. }`
    If(u32, Vec<Statement>, Vec<Statement>),
    /// `while (f()) { .. }`
    While(Vec<Statement>),
    /// `do { .. } while (f())`
    DoWhile(Vec<Statement>),
    /// `try { .. } catch { .. } finally { .. }`
    Try(Vec<Statement>, Vec<Statement>, Option<Vec<Statement>>),
    Return,
    Jump(LoopJump),
}

use Statement::{Copy, DoWhile, If, Jump, Require, RequireFlag, Return, Test, Try, While, Write};

/// A small reproducible source of choices (xorshift).
struct Choices(u64);

impl Choices {
    fn below(&mut self, bound: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        u32::try_from(self.0 % u64::from(bound)).expect("below a u32")
    }

    fn object(&mut self) -> u32 {
        self.below(OBJECTS)
    }

    fn flag(&mut self) -> u32 {
        OBJECTS + self.below(VARIABLES - OBJECTS)
    }

    fn block(&mut self, depth: u32, in_loop: bool) -> Vec<Statement> {
        (0..=self.below(4))
            .map(|_| self.statement(depth, in_loop))
            .collect()
    }

    fn statement(&mut self, depth: u32, in_loop: bool) -> Statement {
        let kinds = if depth == 0 { 14 } else { 22 };
        match self.below(kinds) {
            0 | 1 => Write(self.below(VARIABLES)),
            2..=4 => Copy(self.object(), self.object()),
            5 => Copy(self.flag(), self.flag()),
            6 | 7 => Test(self.flag(), self.object()),
            8 | 9 => Require(self.object()),
            10 | 11 => RequireFlag(self.flag(), self.below(2) == 0),
            12 if in_loop => Jump(LoopJump::Break),
            13 if in_loop => Jump(LoopJump::Continue),
            12 | 13 => Return,
            14..=16 => If(
                self.object(),
                self.block(depth - 1, in_loop),
                self.block(depth - 1, in_loop),
            ),
            17 => While(self.block(depth - 1, true)),
            18 => DoWhile(self.block(depth - 1, true)),
            _ => Try(
                self.block(depth - 1, in_loop),
                self.block(depth - 1, in_loop),
                (self.below(2) == 0).then(|| self.block(depth - 1, in_loop)),
            ),
        }
    }
}

fn add_written(block: &[Statement], written: &mut FxHashSet<NarrowTarget<'_>>) {
    for statement in block {
        match statement {
            Write(place) | Copy(place, _) | Test(place, _) => {
                written.insert(local(*place));
            }
            If(_, first, second) => {
                add_written(first, written);
                add_written(second, written);
            }
            While(body) | DoWhile(body) => add_written(body, written),
            Try(body, catch, finally) => {
                add_written(body, written);
                add_written(catch, written);
                add_written(finally.as_deref().unwrap_or_default(), written);
            }
            Require(_) | RequireFlag(..) | Return | Jump(_) => {}
        }
    }
}

fn written<'db>(block: &[Statement]) -> FxHashSet<NarrowTarget<'db>> {
    let mut places = FxHashSet::default();
    add_written(block, &mut places);
    places
}

/// Take `block` as the inference walk does. `loops` is the number of loops
/// around it.
fn walk<'db>(flow: &mut InferenceFlow<'db>, block: &[Statement], loops: usize) {
    for statement in block {
        walk_statement(flow, statement, loops);
    }
}

fn walk_statement<'db>(flow: &mut InferenceFlow<'db>, statement: &Statement, loops: usize) {
    match statement {
        Write(place) => flow.clear_target(&local(*place)),
        Copy(place, source) => {
            if place != source {
                flow.clear_target(&local(*place));
                flow.alias(&local(*place), &local(*source));
            }
        }
        Test(flag, object) => {
            flow.clear_target(&local(*flag));
            flow.record_implications(
                binding(*flag),
                VariableImplications {
                    on_true: vec![(local(*object), Narrowing::NotNull)],
                    on_false: vec![(local(*object), Narrowing::Null)],
                    ..VariableImplications::default()
                },
            );
        }
        Require(object) => flow.narrow_target(&local(*object), Narrowing::NotNull),
        RequireFlag(flag, holds) => {
            let implied = flow
                .implications_for(&local(*flag))
                .map_or_else(Vec::new, |implied| {
                    if *holds {
                        implied.on_true.clone()
                    } else {
                        implied.on_false.clone()
                    }
                });
            for (place, fact) in implied {
                flow.narrow_target(&place, fact);
            }
        }
        If(object, then, otherwise) => super::branch(
            flow,
            |flow| {
                flow.narrow_target(&local(*object), Narrowing::NotNull);
                walk(flow, then, loops);
            },
            |flow| {
                flow.narrow_target(&local(*object), Narrowing::Null);
                walk(flow, otherwise, loops);
            },
        ),
        While(body) => walk_loop(flow, body, loops, true),
        DoWhile(body) => walk_loop(flow, body, loops, false),
        Try(body, catch, finally) => {
            flow.begin_try();
            walk(flow, body, loops);
            flow.finish_try_body(&written(body));
            walk(flow, catch, loops);
            flow.finish_try_catch(&written(catch));
            if let Some(finally) = finally {
                flow.begin_try_finally();
                walk(flow, finally, loops);
                flow.finish_try_finally(&written(finally));
            } else {
                flow.finish_try_without_finally();
            }
        }
        Return => flow.end_normal_flow(),
        Jump(kind) => {
            flow.record_loop_jump(loops - 1, expr(99), SmallVec::new(), *kind);
            flow.end_normal_flow();
        }
    }
}

fn walk_loop<'db>(
    flow: &mut InferenceFlow<'db>,
    body: &[Statement],
    loops: usize,
    tests_first: bool,
) {
    let id = expr(u32::try_from(loops).expect("a small depth"));
    let none = FxHashSet::default();
    for place in written(body) {
        flow.clear_target(&place);
    }
    flow.begin_loop(id, 0);
    let leave = |flow: &mut InferenceFlow<'db>| {
        super::branch(
            flow,
            |flow| walk_statement(flow, &Jump(LoopJump::Break), loops + 1),
            |_| {},
        );
    };
    if tests_first {
        leave(flow);
    }
    walk(flow, body, loops + 1);
    if !tests_first {
        flow.finish_loop_body(id, &none);
        leave(flow);
    }
    flow.finish_loop(id, &none);
}

/// The sets of states in which runs leave a block.
#[derive(Clone, Copy, Default)]
struct Runs {
    normal: u32,
    breaks: u32,
    continues: u32,
    /// An exception can come between any two statements.
    thrown: u32,
}

fn holds(state: u32, variable: u32) -> bool {
    (state >> variable) & 1 == 1
}

fn states_where(condition: impl Fn(u32) -> bool) -> u32 {
    (0..1 << VARIABLES)
        .filter(|&state| condition(state))
        .fold(0, |states, state| states | (1 << state))
}

/// The states that `next` gives for those of `states`.
fn map_states(states: u32, next: impl Fn(u32) -> u32) -> u32 {
    (0..1 << VARIABLES)
        .filter(|&state| holds(states, state))
        .fold(0, |mapped, state| mapped | next(state))
}

fn assigned(state: u32, variable: u32, value: bool) -> u32 {
    1 << ((state & !(1 << variable)) | (u32::from(value) << variable))
}

fn run(states: u32, block: &[Statement]) -> Runs {
    let mut runs = Runs {
        normal: states,
        thrown: states,
        ..Runs::default()
    };
    for statement in block {
        let step = run_statement(runs.normal, statement);
        runs.normal = step.normal;
        runs.breaks |= step.breaks;
        runs.continues |= step.continues;
        runs.thrown |= step.thrown | step.normal;
    }
    runs
}

fn run_statement(states: u32, statement: &Statement) -> Runs {
    let normal = |normal| Runs {
        normal,
        ..Runs::default()
    };
    match statement {
        Write(place) => normal(map_states(states, |state| {
            assigned(state, *place, true) | assigned(state, *place, false)
        })),
        Copy(place, source) | Test(place, source) => normal(map_states(states, |state| {
            assigned(state, *place, holds(state, *source))
        })),
        Require(object) => normal(states & states_where(|state| holds(state, *object))),
        RequireFlag(flag, value) => {
            normal(states & states_where(|state| holds(state, *flag) == *value))
        }
        If(object, then, otherwise) => {
            let non_null = states_where(|state| holds(state, *object));
            let then = run(states & non_null, then);
            let otherwise = run(states & !non_null, otherwise);
            Runs {
                normal: then.normal | otherwise.normal,
                breaks: then.breaks | otherwise.breaks,
                continues: then.continues | otherwise.continues,
                thrown: then.thrown | otherwise.thrown,
            }
        }
        While(body) => run_loop(states, body, true),
        DoWhile(body) => run_loop(states, body, false),
        Try(body, catch, finally) => {
            let body = run(states, body);
            let catch = run(body.thrown, catch);
            let runs = Runs {
                normal: body.normal | catch.normal,
                breaks: body.breaks | catch.breaks,
                continues: body.continues | catch.continues,
                thrown: body.thrown | catch.thrown,
            };
            finally
                .as_ref()
                .map_or(runs, |finally| run_finally(runs, finally))
        }
        Return => Runs::default(),
        Jump(LoopJump::Break) => Runs {
            breaks: states,
            ..Runs::default()
        },
        Jump(LoopJump::Continue) => Runs {
            continues: states,
            ..Runs::default()
        },
    }
}

/// Every way out of the `try` runs the `finally` and then goes on, unless the
/// `finally` itself goes elsewhere.
fn run_finally(runs: Runs, finally: &[Statement]) -> Runs {
    let after = |states| run(states, finally);
    let all = after(runs.normal | runs.breaks | runs.continues | runs.thrown);
    Runs {
        normal: after(runs.normal).normal,
        breaks: after(runs.breaks).normal | all.breaks,
        continues: after(runs.continues).normal | all.continues,
        thrown: all.thrown,
    }
}

fn run_loop(states: u32, body: &[Statement], tests_first: bool) -> Runs {
    let mut entry = states;
    loop {
        let runs = run(entry, body);
        let repeated = entry | runs.normal | runs.continues;
        if repeated == entry {
            let tested = if tests_first {
                entry
            } else {
                runs.normal | runs.continues
            };
            return Runs {
                normal: tested | runs.breaks,
                thrown: runs.thrown,
                ..Runs::default()
            };
        }
        entry = repeated;
    }
}

/// Check all that `flow` knows against the states at its point, and count the
/// facts about places.
fn check(flow: &InferenceFlow<'_>, states: u32, program: &[Statement]) -> usize {
    let always = |condition: &dyn Fn(u32) -> bool| states & !states_where(condition) == 0;
    assert!(
        flow.has_normal_flow() || states == 0,
        "a run gets past {program:#?}"
    );
    let mut facts = 0;
    let fact_holds = |state: u32, place: &NarrowTarget<'_>, fact: &Narrowing<'_>| {
        let object = (0..OBJECTS)
            .find(|&object| *place == local(object))
            .expect("facts are about objects");
        holds(state, object) == (*fact == Narrowing::NotNull)
    };
    for variable in 0..VARIABLES {
        for fact in known(flow, &local(variable)) {
            facts += 1;
            assert!(
                always(&|state| fact_holds(state, &local(variable), &fact)),
                "{fact:?} does not hold about {variable} after {program:#?}"
            );
        }
        if let Some(implied) = flow.implications_for(&local(variable)) {
            for (value, implied) in [(true, &implied.on_true), (false, &implied.on_false)] {
                for (place, fact) in implied {
                    assert!(
                        always(&|state| holds(state, variable) != value
                            || fact_holds(state, place, fact)),
                        "{variable} == {value} does not imply {fact:?} about {place:?} \
                         after {program:#?}"
                    );
                }
            }
        }
        for other in 0..variable {
            if flow.representative(&local(variable)) == flow.representative(&local(other)) {
                assert!(
                    always(&|state| holds(state, variable) == holds(state, other)),
                    "{variable} is no copy of {other} after {program:#?}"
                );
            }
        }
    }
    facts
}

/// What the flow knows after a program is true whichever way the program got
/// there.
#[test]
fn no_run_of_a_program_contradicts_the_facts_after_it() {
    let db = TestDb::default();
    let mut choices = Choices(0x9E37_79B9_7F4A_7C15);
    let mut facts = 0;
    let mut reached = 0;
    for _ in 0..4000 {
        let program = choices.block(3, false);
        let mut flow = flow(db.db());
        walk(&mut flow, &program, 0);
        let states = run(ALL_STATES, &program).normal;
        facts += check(&flow, states, &program);
        reached += usize::from(states != 0);
    }
    // The programs must leave something to check.
    assert!(facts > 1000, "{facts} facts");
    assert!(reached > 1000, "{reached} programs that end");
}
