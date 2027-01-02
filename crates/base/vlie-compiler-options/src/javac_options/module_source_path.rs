// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Why javac rejects a `--module-source-path`, decided without writing out
//! the paths its `{a,b}` alternatives stand for.

/// What javac says of a pattern whose `{` and `}` don't pair.
const MISMATCHED_BRACES: &str = "mismatched braces";

/// Why javac rejects `value` as a `--module-source-path`, in its own words,
/// or `None` when it accepts it: `Locations.ModuleSourcePathLocationHandler`
/// expands the `{a,b}` alternatives of every part, failing on unbalanced
/// braces, and then accepts a `*` only as a whole segment, once, after a
/// separator. It names the first path that breaks the rule, in the order it
/// expands them: the leftmost alternatives first. A module-specific form,
/// `module=path`, is read as paths and never fails here.
///
/// Takes linear time and space and no recursion, so a large valid value is
/// accepted and a deeply nested one exhausts neither the stack nor the memory
/// (`REQ-6913`, `REQ-9889`).
pub(super) fn module_source_path_error(value: &str) -> Option<String> {
    if is_module_specific(value) {
        return None;
    }
    let separator = if cfg!(windows) { ';' } else { ':' };
    let Some(patterns) = value
        .split(separator)
        .map(Pattern::parse)
        .collect::<Option<Vec<_>>>()
    else {
        return Some(MISMATCHED_BRACES.to_owned());
    };
    patterns
        .iter()
        .find_map(Pattern::first_rejected_path)
        .map(|path| format!("illegal use of * in {path}"))
}

/// Whether `value` is `module=path`, whose name javac matches as
/// `[\p{Alnum}$_.]+`, ASCII letters and digits alone.
fn is_module_specific(value: &str) -> bool {
    value.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'$' | b'_' | b'.'))
    })
}

/// How far a path has been read when its next character is judged.
#[derive(Copy, Clone)]
enum Reading {
    /// Nothing is read.
    Start,
    /// A separator was read last, and no `*`.
    Separator,
    /// Another character was read last, and no `*`.
    Name,
    /// A `*` segment was read last.
    Star,
    /// The separator after the `*` segment is read.
    AfterStar,
    /// The path breaks the rule, whatever follows.
    Rejected,
}

impl Reading {
    const ALL: [Self; 6] = [
        Self::Start,
        Self::Separator,
        Self::Name,
        Self::Star,
        Self::AfterStar,
        Self::Rejected,
    ];

    /// The state after one more character.
    fn then(self, c: char) -> Self {
        let separator = c == '/' || c == std::path::MAIN_SEPARATOR;
        match (self, c) {
            (Self::Rejected, _) => Self::Rejected,
            (Self::Separator, '*') => Self::Star,
            (_, '*') => Self::Rejected,
            (Self::Star, _) if !separator => Self::Rejected,
            (Self::Star | Self::AfterStar, _) => Self::AfterStar,
            (Self::Start | Self::Separator | Self::Name, _) if separator => Self::Separator,
            (Self::Start | Self::Separator | Self::Name, _) => Self::Name,
        }
    }

    fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// The states a part of a pattern can leave a path in, one set of
/// [`Reading::bit`]s for each state it can begin in.
type Ends = [u8; Reading::ALL.len()];

/// The states that `ends` can lead into `goal` from.
fn leading_into(ends: &Ends, goal: u8) -> u8 {
    Reading::ALL
        .into_iter()
        .filter(|state| ends[*state as usize] & goal != 0)
        .fold(0, |states, state| states | state.bit())
}

enum Shape<'a> {
    /// Text without braces.
    Text(&'a str),
    /// The nodes one after the other.
    Sequence(Vec<usize>),
    /// One of the nodes.
    Alternatives(Vec<usize>),
}

struct Node<'a> {
    shape: Shape<'a>,
    ends: Ends,
}

/// A path with `{a,b}` alternatives. Every node follows the nodes it is made
/// of, and the last node is the whole pattern.
struct Pattern<'a> {
    nodes: Vec<Node<'a>>,
}

/// The alternatives and the unfinished sequence of a `{` whose `}` isn't read.
#[derive(Default)]
struct Group {
    alternatives: Vec<usize>,
    sequence: Vec<usize>,
}

impl<'a> Pattern<'a> {
    /// Reads `value`, or returns `None` when its braces don't pair. A `,`
    /// outside braces is text.
    fn parse(value: &'a str) -> Option<Self> {
        let mut pattern = Self { nodes: Vec::new() };
        let mut enclosing: Vec<Group> = Vec::new();
        let mut group = Group::default();
        let mut text = 0;
        for (at, c) in value.char_indices() {
            if !(matches!(c, '{' | '}') || (c == ',' && !enclosing.is_empty())) {
                continue;
            }
            if text < at {
                let read = pattern.add(Shape::Text(&value[text..at]));
                group.sequence.push(read);
            }
            text = at + 1;
            if c == '{' {
                enclosing.push(std::mem::take(&mut group));
                continue;
            }
            let sequence = std::mem::take(&mut group.sequence);
            let alternative = pattern.add(Shape::Sequence(sequence));
            group.alternatives.push(alternative);
            if c == '}' {
                let closed = std::mem::replace(&mut group, enclosing.pop()?);
                let choice = pattern.add(Shape::Alternatives(closed.alternatives));
                group.sequence.push(choice);
            }
        }
        if !enclosing.is_empty() {
            return None;
        }
        let rest = pattern.add(Shape::Text(&value[text..]));
        group.sequence.push(rest);
        pattern.add(Shape::Sequence(group.sequence));
        Some(pattern)
    }

    /// Adds a node made of nodes that are already in the pattern.
    fn add(&mut self, shape: Shape<'a>) -> usize {
        let ends = Reading::ALL.map(|start| match &shape {
            Shape::Text(text) => text.chars().fold(start, Reading::then).bit(),
            Shape::Sequence(parts) => parts.iter().fold(start.bit(), |states, &part| {
                Reading::ALL
                    .into_iter()
                    .filter(|state| states & state.bit() != 0)
                    .fold(0, |after, state| {
                        after | self.nodes[part].ends[state as usize]
                    })
            }),
            Shape::Alternatives(parts) => parts.iter().fold(0, |states, &part| {
                states | self.nodes[part].ends[start as usize]
            }),
        });
        self.nodes.push(Node { shape, ends });
        self.nodes.len() - 1
    }

    /// The first path in javac's order that breaks the rule about `*`.
    fn first_rejected_path(&self) -> Option<String> {
        let whole = self.nodes.len().checked_sub(1)?;
        let rejected = Reading::Rejected.bit();
        if self.nodes[whole].ends[Reading::Start as usize] & rejected == 0 {
            return None;
        }
        let mut path = String::new();
        let mut state = Reading::Start;
        // The nodes still to write, the next one last, each with the states it
        // must end in for the nodes after it to break the rule.
        let mut pending = vec![(whole, rejected)];
        while let Some((node, goal)) = pending.pop() {
            match &self.nodes[node].shape {
                Shape::Text(text) => {
                    path.push_str(text);
                    state = text.chars().fold(state, Reading::then);
                }
                Shape::Sequence(parts) => {
                    let mut goal = goal;
                    for &part in parts.iter().rev() {
                        pending.push((part, goal));
                        goal = leading_into(&self.nodes[part].ends, goal);
                    }
                }
                Shape::Alternatives(parts) => pending.extend(
                    parts
                        .iter()
                        .find(|&&part| self.nodes[part].ends[state as usize] & goal != 0)
                        .map(|&part| (part, goal)),
                ),
            }
        }
        Some(path)
    }
}
