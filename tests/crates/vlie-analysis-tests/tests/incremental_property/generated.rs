// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Generated step sequences over a workspace of two modules, whose files are
//! missing, malformed, empty, removed and created again.

use std::collections::BTreeSet;
use std::sync::Arc;

use super::{Step, Texts, assert_steps_match_fresh};

/// A file of the workspace and the texts it can have. The first is well
/// formed, and what the others depend on.
struct Slot {
    path: &'static str,
    texts: &'static [&'static str],
}

/// A text that doesn't parse, for a file of each language. An unclosed
/// declaration leaves the parser most to recover from.
const MALFORMED: [&str; 5] = [
    "module a { requires ; exports p.a to ; exports",
    "module b { exports p.b; } module b {",
    "package p.b; public class Base { int value( { return",
    "package p.b class Helper { fun f(: Int = }",
    "module",
];

const WORKSPACE: [Slot; 6] = [
    Slot {
        path: "a/module-info.java",
        texts: &[
            "module a { requires b; exports p.a; }",
            "module a { requires transitive b; exports p.a to b; uses p.b.Base; }",
            "@Deprecated(forRemoval = true) module a { opens p.a; }",
            "module b { exports p.a; }",
            MALFORMED[0],
            "",
        ],
    },
    Slot {
        path: "b/module-info.java",
        texts: &[
            "module b { exports p.b; }",
            "module b { }",
            "module b { requires a; exports p.b; provides p.b.Base with p.b.Base; }",
            MALFORMED[1],
            MALFORMED[4],
            "",
        ],
    },
    Slot {
        path: "b/p/b/Base.java",
        texts: &[
            "package p.b; public class Base { public int value() { return 1; } }",
            "package p.b; public final class Base { public String value() { return \"\"; } }",
            "package p.c; public class Base { }",
            MALFORMED[2],
            "",
        ],
    },
    Slot {
        path: "b/p/b/Helper.kt",
        texts: &[
            "package p.b\nopen class Helper { fun help(b: Base): Int = b.value() }",
            "package p.b\nclass Helper { fun help(b: Base) = b.value() }",
            MALFORMED[3],
            "",
        ],
    },
    Slot {
        path: "a/p/a/Use.java",
        texts: &[
            "package p.a; import p.b.Base; class Use extends Base { int u = value(); }",
            "package p.a; class Use { p.b.Base b; int u = b.value(); }",
            "",
        ],
    },
    Slot {
        path: "a/p/a/Call.kt",
        texts: &[
            "package p.a\nimport p.b.Helper\nclass Call : Helper() { fun c() = help(p.b.Base()) }",
            "package p.a\nfun c(h: p.b.Helper, b: p.b.Base): Int { return h.help(b) }",
            "",
        ],
    },
];

/// SplitMix64, so that a seed names one sequence on every platform.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^= mixed >> 31;
        let limit = u64::try_from(limit).unwrap();
        usize::try_from(mixed % limit).unwrap()
    }
}

/// What a generated sequence did to the workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Event {
    StartsMissing,
    Malformed,
    Emptied,
    Removed,
    CreatedAgain,
    Edited,
}

/// A start and `length` steps, which `random` chooses, and what they did.
fn sequence(
    random: &mut Random,
    length: usize,
) -> (Texts<'static>, Vec<Step<'static>>, BTreeSet<Event>) {
    let mut events = BTreeSet::new();
    // One file in four is missing at first.
    let start: Vec<_> = WORKSPACE
        .iter()
        .map(|slot| (slot.path, (random.below(4) > 0).then_some(slot.texts[0])))
        .collect();
    let mut texts: Vec<Option<&str>> = start.iter().map(|&(_, text)| text).collect();
    if texts.contains(&None) {
        events.insert(Event::StartsMissing);
    }
    let mut removed = [false; WORKSPACE.len()];
    let steps = (0..length)
        .map(|_| {
            let at = random.below(WORKSPACE.len());
            let Slot { path, texts: pool } = WORKSPACE[at];
            if texts[at].is_some() && random.below(4) == 0 {
                texts[at] = None;
                removed[at] = true;
                events.insert(Event::Removed);
                return Step::Delete(path);
            }
            let others: Vec<&str> = pool
                .iter()
                .copied()
                .filter(|&text| texts[at] != Some(text))
                .collect();
            let text = others[random.below(others.len())];
            if text.is_empty() {
                events.insert(Event::Emptied);
            } else if MALFORMED.contains(&text) {
                events.insert(Event::Malformed);
            }
            if texts[at].replace(text).is_some() {
                events.insert(Event::Edited);
                Step::Edit(path, text)
            } else {
                if removed[at] {
                    events.insert(Event::CreatedAgain);
                }
                Step::Create(path, text)
            }
        })
        .collect();
    (Texts(start), steps, events)
}

/// A database whose compilation states `--add-modules ALL-MODULE-PATH`,
/// which javac rejects while a compilation holds a module declaration.
fn with_all_module_path(mut db: vlie_salsa::TestDb) -> vlie_salsa::TestDb {
    let args = ["--add-modules", "ALL-MODULE-PATH"].map(str::to_owned);
    let options = vlie_salsa::CompilerOptions::new(
        db.db(),
        Default::default(),
        Default::default(),
        Arc::new(vlie_salsa::JavacOptions::parse(&args)),
        Default::default(),
        Arc::default(),
    );
    db.db_mut().set_compiler_options(options);
    db
}

/// Every answer of a warm database is a fresh one's after each step of a
/// generated sequence, whatever state its files are in.
#[test]
fn generated_sequences_answer_as_a_fresh_database() {
    const LENGTH: usize = 8;
    // Each of these seeds does everything a sequence can do to a file.
    for seed in [2, 7, 8] {
        let (texts, steps, events) = sequence(&mut Random(seed), LENGTH);
        assert_eq!(
            events.into_iter().collect::<Vec<_>>(),
            [
                Event::StartsMissing,
                Event::Malformed,
                Event::Emptied,
                Event::Removed,
                Event::CreatedAgain,
                Event::Edited,
            ],
            "seed {seed}: {steps:?}"
        );
        let name = format!("seed {seed}");
        let states = assert_steps_match_fresh(&name, texts, &steps, with_all_module_path);
        assert_eq!(states.len(), LENGTH + 1);
        // A sequence that leaves the graph alone would prove nothing of it.
        assert!(
            states
                .windows(2)
                .any(|pair| pair[0].modules != pair[1].modules),
            "{name}: {steps:?}"
        );
    }
}

/// The one descriptor of a workspace is removed, created again, emptied and
/// left unfinished. The graph holds its module while its name can be read.
/// The compilation's finding needs a descriptor that parses, as javac reads
/// no module after a syntax error.
#[test]
fn the_graph_and_the_compilation_follow_a_descriptor() {
    let descriptor = "b/module-info.java";
    let module = WORKSPACE[1].texts[0];
    let texts = Texts(vec![
        (descriptor, Some(module)),
        (WORKSPACE[2].path, Some(WORKSPACE[2].texts[0])),
    ]);
    let steps = [
        Step::Delete(descriptor),
        Step::Create(descriptor, ""),
        Step::Edit(descriptor, "module b { exports"),
        Step::Edit(descriptor, "exports p.b;"),
        Step::Edit(descriptor, module),
    ];
    let states = assert_steps_match_fresh("one descriptor", texts, &steps, with_all_module_path);
    let expected = [
        (true, true),
        (false, false),
        (false, false),
        (true, false),
        (false, false),
        (true, true),
    ];
    for (at, (state, (named, compiled))) in states.iter().zip(expected).enumerate() {
        let module = state
            .modules
            .iter()
            .any(|line| line.starts_with("module b"));
        assert_eq!(module, named, "state {at}: {:#?}", state.modules);
        let rejected = state
            .compilation
            .iter()
            .any(|line| line.contains("AllModulePathInvalid"));
        assert_eq!(rejected, compiled, "state {at}: {:#?}", state.compilation);
    }
    assert_eq!(states[0], states[5], "the last text is the first");
}
