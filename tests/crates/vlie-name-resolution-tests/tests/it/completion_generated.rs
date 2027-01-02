// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Generated Java statements against the rules of JLS 14.22 written out one
//! by one: whether a block can complete normally, and whether the walk finds
//! a statement that can't be reached.

use rustc_hash::FxHashSet;
use vlie_hir_queries::function_body;
use vlie_name_resolution::completion::{body_ends_alive, body_walks, can_complete_normally};
use vlie_name_resolution::file_import_map;

use crate::constant_probe::{java_db, method};

enum Statement {
    Step,
    Return,
    /// A `break` to the nearest loop or `switch`, or to the label of the
    /// enclosing labeled statement with this number.
    Break(Option<usize>),
    Continue,
    Block(Vec<Statement>),
    If(Box<Statement>, Option<Box<Statement>>),
    While(Condition, Box<Statement>),
    Do(Box<Statement>, Condition),
    Label(usize, Box<Statement>),
    TryCatch(Box<Statement>, Box<Statement>),
    TryFinally(Box<Statement>, Box<Statement>),
    Synchronized(Box<Statement>),
    Switch {
        groups: Vec<Statement>,
        has_default: bool,
    },
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Condition {
    True,
    Variable,
}

impl Condition {
    fn text(self) -> &'static str {
        match self {
            Self::True => "1 < 2",
            Self::Variable => "x",
        }
    }
}

impl Statement {
    fn text(&self) -> String {
        match self {
            Self::Step => "n++;".to_owned(),
            Self::Return => "return 1;".to_owned(),
            Self::Break(None) => "break;".to_owned(),
            Self::Break(Some(label)) => format!("break L{label};"),
            Self::Continue => "continue;".to_owned(),
            Self::Block(statements) => {
                let statements: Vec<_> = statements.iter().map(Self::text).collect();
                format!("{{ {} }}", statements.join(" "))
            }
            Self::If(then, None) => format!("if (x) {{ {} }}", then.text()),
            Self::If(then, Some(other)) => {
                format!("if (x) {{ {} }} else {{ {} }}", then.text(), other.text())
            }
            Self::While(condition, body) => {
                format!("while ({}) {{ {} }}", condition.text(), body.text())
            }
            Self::Do(body, condition) => {
                format!("do {{ {} }} while ({});", body.text(), condition.text())
            }
            Self::Label(label, body) => format!("L{label}: {{ {} }}", body.text()),
            Self::TryCatch(body, handler) => format!(
                "try {{ {} }} catch (RuntimeException e) {{ {} }}",
                body.text(),
                handler.text()
            ),
            Self::TryFinally(body, cleanup) => {
                format!("try {{ {} }} finally {{ {} }}", body.text(), cleanup.text())
            }
            Self::Synchronized(body) => format!("synchronized (this) {{ {} }}", body.text()),
            Self::Switch {
                groups,
                has_default,
            } => {
                let last = groups.len() - 1;
                let groups: Vec<_> = groups
                    .iter()
                    .enumerate()
                    .map(|(index, group)| match index == last && *has_default {
                        true => format!("default: {}", group.text()),
                        false => format!("case {index}: {}", group.text()),
                    })
                    .collect();
                format!("switch (n) {{ {} }}", groups.join(" "))
            }
        }
    }
}

/// How a reachable statement ends.
#[derive(Default)]
struct End {
    completes: bool,
    /// A `break` or a `continue` leaves to the nearest statement that takes
    /// one, no abrupt `finally` being in its way.
    breaks: bool,
    continues: bool,
    /// The labels a `break` leaves to.
    labels: FxHashSet<usize>,
    /// A statement in it can't be reached.
    has_dead_code: bool,
}

impl End {
    fn completing(completes: bool) -> Self {
        Self {
            completes,
            ..Self::default()
        }
    }

    /// Adds the ways `other` can be left, but for completing normally.
    fn with_jumps_of(mut self, other: &Self) -> Self {
        self.breaks |= other.breaks;
        self.continues |= other.continues;
        self.labels.extend(&other.labels);
        self.has_dead_code |= other.has_dead_code;
        self
    }
}

/// JLS 14.22, a rule for each kind of statement.
fn end_of(statement: &Statement) -> End {
    match statement {
        Statement::Step => End::completing(true),
        Statement::Return => End::default(),
        Statement::Break(None) => End {
            breaks: true,
            ..End::default()
        },
        Statement::Break(Some(label)) => End {
            labels: FxHashSet::from_iter([*label]),
            ..End::default()
        },
        Statement::Continue => End {
            continues: true,
            ..End::default()
        },
        Statement::Block(statements) => {
            let mut end = End::completing(true);
            for statement in statements {
                if !end.completes {
                    end.has_dead_code = true;
                    break;
                }
                let next = end_of(statement);
                end.completes = next.completes;
                end = end.with_jumps_of(&next);
            }
            end
        }
        Statement::If(then, None) => End::completing(true).with_jumps_of(&end_of(then)),
        Statement::If(then, Some(other)) => {
            let (then, other) = (end_of(then), end_of(other));
            End::completing(then.completes || other.completes)
                .with_jumps_of(&then)
                .with_jumps_of(&other)
        }
        Statement::While(condition, body) => {
            let body = end_of(body);
            let completes = *condition != Condition::True || body.breaks;
            left_loop(completes, &body)
        }
        Statement::Do(body, condition) => {
            let body = end_of(body);
            let tests = body.completes || body.continues;
            let completes = (tests && *condition != Condition::True) || body.breaks;
            left_loop(completes, &body)
        }
        Statement::Label(label, body) => {
            let mut body = end_of(body);
            body.completes |= body.labels.remove(label);
            body
        }
        Statement::TryCatch(body, handler) => {
            let (body, handler) = (end_of(body), end_of(handler));
            End::completing(body.completes || handler.completes)
                .with_jumps_of(&body)
                .with_jumps_of(&handler)
        }
        Statement::TryFinally(body, cleanup) => {
            let (body, cleanup) = (end_of(body), end_of(cleanup));
            if cleanup.completes {
                End::completing(body.completes)
                    .with_jumps_of(&body)
                    .with_jumps_of(&cleanup)
            } else {
                End {
                    has_dead_code: body.has_dead_code || cleanup.has_dead_code,
                    ..cleanup
                }
            }
        }
        Statement::Synchronized(body) => end_of(body),
        Statement::Switch {
            groups,
            has_default,
        } => {
            let groups: Vec<_> = groups.iter().map(end_of).collect();
            let last = groups.last().is_none_or(|group| group.completes);
            let mut end = End::default();
            for group in &groups {
                end = end.with_jumps_of(group);
            }
            end.completes = !has_default || last || end.breaks;
            end.breaks = false;
            end
        }
    }
}

/// A loop takes the `break` and the `continue` that name no label.
fn left_loop(completes: bool, body: &End) -> End {
    End {
        breaks: false,
        continues: false,
        ..End::completing(completes).with_jumps_of(body)
    }
}

/// Generates statements from a fixed seed.
struct Generator {
    state: u64,
    labels: usize,
}

/// What a statement is inside of.
#[derive(Copy, Clone, Default)]
struct Around {
    /// The labels in reach are those from here up to `labels`.
    labels: usize,
    takes_break: bool,
    takes_continue: bool,
}

impl Generator {
    fn below(&mut self, bound: usize) -> usize {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        (self.state % bound as u64) as usize
    }

    fn condition(&mut self) -> Condition {
        match self.below(2) {
            0 => Condition::True,
            _ => Condition::Variable,
        }
    }

    fn jump(&mut self, around: Around) -> Statement {
        match self.below(5) {
            0 if around.takes_break => Statement::Break(None),
            1 if around.takes_continue => Statement::Continue,
            2 if around.labels > 0 => Statement::Break(Some(self.below(around.labels))),
            3 => Statement::Return,
            _ => Statement::Step,
        }
    }

    fn boxed(&mut self, depth: usize, around: Around) -> Box<Statement> {
        Box::new(self.statement(depth, around))
    }

    fn statement(&mut self, depth: usize, around: Around) -> Statement {
        if depth == 0 {
            return self.jump(around);
        }
        let depth = depth - 1;
        let in_loop = Around {
            takes_break: true,
            takes_continue: true,
            ..around
        };
        match self.below(11) {
            0 | 1 => {
                let count = 1 + self.below(3);
                Statement::Block((0..count).map(|_| self.statement(depth, around)).collect())
            }
            2 => Statement::If(self.boxed(depth, around), None),
            3 => Statement::If(self.boxed(depth, around), Some(self.boxed(depth, around))),
            4 => Statement::While(self.condition(), self.boxed(depth, in_loop)),
            5 => Statement::Do(self.boxed(depth, in_loop), self.condition()),
            6 => {
                // Labels nest, so each has the number of those around it.
                let inner = Around {
                    labels: around.labels + 1,
                    ..around
                };
                self.labels += 1;
                Statement::Label(around.labels, self.boxed(depth, inner))
            }
            7 => Statement::TryCatch(self.boxed(depth, around), self.boxed(depth, around)),
            8 => Statement::TryFinally(self.boxed(depth, around), self.boxed(depth, around)),
            9 => Statement::Synchronized(self.boxed(depth, around)),
            _ => {
                let inner = Around {
                    takes_break: true,
                    ..around
                };
                let count = 1 + self.below(3);
                Statement::Switch {
                    groups: (0..count).map(|_| self.statement(depth, inner)).collect(),
                    has_default: self.below(2) == 0,
                }
            }
        }
    }
}

#[test]
fn a_block_completes_by_the_rules_of_its_statements() {
    let mut generator = Generator {
        state: 0x2545_F491_4F6C_DD1D,
        labels: 0,
    };
    let statements: Vec<_> = (0..600)
        .map(|index| generator.statement(1 + index % 4, Around::default()))
        .collect();
    let methods: String = statements
        .iter()
        .enumerate()
        .map(|(index, statement)| format!("int m{index}() {{ {} }}\n", statement.text()))
        .collect();
    let db = java_db(&[
        &format!("class C {{\nboolean x;\nint n;\n{methods}}}\n"),
        "package java.lang; public class RuntimeException {}",
    ]);
    let db = db.db();
    let mut kinds = FxHashSet::default();
    for (index, statement) in statements.iter().enumerate() {
        let func = method(db, "C", &format!("m{index}"));
        let body = function_body(db, func);
        let fim = file_import_map(db, db.lookup_file(func.file(db)).unwrap());
        let root = body.body.body_expr.unwrap();
        let enhanced = FxHashSet::default();
        let walk = body_walks(db, &fim, func, &body, &enhanced).body;
        let expected = end_of(statement);
        let text = statement.text();
        assert_eq!(walk.can_complete_normally, expected.completes, "{text}");
        assert_eq!(
            can_complete_normally(db, &fim, func, &body, root),
            expected.completes,
            "{text}"
        );
        assert_eq!(
            !walk.unreachable.is_empty(),
            expected.has_dead_code,
            "dead code in {text}"
        );
        // javac judges the end alone apart only past a statement it reports.
        if !expected.has_dead_code {
            let ends = body_ends_alive(db, &fim, func, &body, &enhanced);
            assert_eq!(ends, expected.completes, "{text}");
            assert_eq!(walk.reaches_end, expected.completes, "{text}");
        }
        kinds.insert((expected.completes, expected.has_dead_code));
    }
    assert_eq!(kinds.len(), 4, "each outcome occurs");
    assert!(generator.labels > 0);
}
