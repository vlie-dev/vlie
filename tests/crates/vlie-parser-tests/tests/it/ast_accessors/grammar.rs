// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Matches the children of a node with the rule its `.ungram` grammar gives
//! the node.

use std::collections::{BTreeMap, BTreeSet};

use ungrammar::{Grammar, Node, Rule};
use vlie_parse_queries::{SyntaxElement, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

/// One language's grammar, with what the generator reads from its names.
pub(super) struct TreeGrammar {
    rules: Grammar,
    /// The rule of each node kind the grammar describes.
    of_kind: BTreeMap<SyntaxKind, Node>,
    /// The kinds each rule name stands for: its own, or those of its
    /// alternatives.
    kinds: BTreeMap<Node, BTreeSet<SyntaxKind>>,
}

/// A child that fills a slot of its parent's rule.
pub(super) struct Filled<'g> {
    /// The slot's name: its label, or its type.
    pub(super) slot: &'g str,
    /// The slot's place in the grammar.
    pub(super) rule: *const Rule,
    pub(super) child: SyntaxNode,
    /// Whether the slot's type is the child's, so that its accessor returns
    /// the child.
    pub(super) is_typed: bool,
}

impl TreeGrammar {
    pub(super) fn new(source: &str) -> Self {
        let rules: Grammar = source.parse().expect("a valid grammar");
        let declared: BTreeMap<String, SyntaxKind> = (0..=u16::MAX)
            .filter_map(SyntaxKind::from_raw)
            .map(|kind| (format!("{kind:?}"), kind))
            .collect();
        let of_kind: BTreeMap<_, _> = rules
            .iter()
            .filter_map(|node| {
                let kind = declared.get(kind_name(&rules[node].name).as_str())?;
                Some((*kind, node))
            })
            .collect();
        let mut kinds = BTreeMap::new();
        for node in rules.iter() {
            collect_kinds(&rules, &declared, &of_kind, node, &mut kinds);
        }
        Self {
            rules,
            of_kind,
            kinds,
        }
    }

    /// The name of the rule of this node kind.
    pub(super) fn rule_of(&self, kind: SyntaxKind) -> Option<&str> {
        let node = self.of_kind.get(&kind)?;
        Some(&self.rules[*node].name)
    }

    /// The slot that each child node of `node` fills, or `None` when the
    /// children don't match the rule.
    pub(super) fn assign(&self, node: &SyntaxNode) -> Option<Vec<Filled<'_>>> {
        let rule = &self.rules[*self.of_kind.get(&node.kind())?].rule;
        let children: Vec<_> = node
            .children_with_tokens()
            .filter(|child| !child.kind().is_trivia() && !is_suspend_of_nullable_type(child))
            .collect();
        let mut filled = Vec::new();
        let goals = Goals {
            head: Goal::Rule(rule, None),
            rest: None,
        };
        self.fill(Some(&goals), &children, 0, &mut filled)
            .then_some(filled)
    }

    /// Whether a slot of the rule `node` can hold a child of this kind. A
    /// `KtExpr` slot also takes what the parser keeps for the syntax analysis
    /// to report.
    fn holds(&self, node: Node, kind: SyntaxKind) -> bool {
        const NO_EXPRESSION: &[SyntaxKind] = &[
            SyntaxKind::KT_ASSIGNMENT_STMT,
            SyntaxKind::KT_DO_WHILE_STMT,
            SyntaxKind::KT_FOR_STMT,
            SyntaxKind::KT_FUN_DECL,
            SyntaxKind::KT_WHILE_STMT,
        ];
        self.kinds[&node].contains(&kind)
            || (self.rules[node].name == "KtExpr" && NO_EXPRESSION.contains(&kind))
    }

    fn fill<'g>(
        &'g self,
        goals: Option<&Goals<'g, '_>>,
        children: &[SyntaxElement],
        at: usize,
        filled: &mut Vec<Filled<'g>>,
    ) -> bool {
        let Some(goals) = goals else {
            return at == children.len();
        };
        let next = |head, rest| Goals { head, rest };
        let (rule, label) = match goals.head {
            Goal::Rule(rule, label) => (rule, label),
            Goal::All([], _) => return self.fill(goals.rest, children, at, filled),
            Goal::All([first, others @ ..], label) => {
                let others = next(Goal::All(others, label), goals.rest);
                let first = next(Goal::Rule(first, label), Some(&others));
                return self.fill(Some(&first), children, at, filled);
            }
            // A round that read nothing would repeat for ever.
            Goal::Again(_, _, start) if start == at => return false,
            Goal::Again(rule, label, _) => (rule, label),
        };
        match rule {
            Rule::Labeled { label, rule } => {
                let goal = next(Goal::Rule(rule, Some(label)), goals.rest);
                self.fill(Some(&goal), children, at, filled)
            }
            Rule::Node(node) => {
                let Some(child) = children
                    .get(at)
                    .and_then(|child| child.as_node())
                    .filter(|child| self.holds(*node, child.kind()))
                else {
                    return false;
                };
                filled.push(Filled {
                    slot: label.unwrap_or(&self.rules[*node].name),
                    rule,
                    child: child.clone(),
                    is_typed: self.kinds[node].contains(&child.kind()),
                });
                self.fill(goals.rest, children, at + 1, filled) || {
                    filled.pop();
                    false
                }
            }
            Rule::Token(token) => {
                children
                    .get(at)
                    .is_some_and(|child| is_token(child, &self.rules[*token].name))
                    && self.fill(goals.rest, children, at + 1, filled)
            }
            Rule::Seq(rules) => {
                let goal = next(Goal::All(rules, None), goals.rest);
                self.fill(Some(&goal), children, at, filled)
            }
            Rule::Alt(rules) => rules.iter().any(|rule| {
                let goal = next(Goal::Rule(rule, label), goals.rest);
                self.fill(Some(&goal), children, at, filled)
            }),
            Rule::Opt(inner) => {
                let goal = next(Goal::Rule(inner, label), goals.rest);
                self.fill(Some(&goal), children, at, filled)
                    || self.fill(goals.rest, children, at, filled)
            }
            Rule::Rep(inner) => {
                let again = next(Goal::Again(rule, label, at), goals.rest);
                let goal = next(Goal::Rule(inner, label), Some(&again));
                self.fill(Some(&goal), children, at, filled)
                    || self.fill(goals.rest, children, at, filled)
            }
        }
    }

    /// Every slot of the node rules, as the rule it belongs to, its name and its
    /// place in the grammar.
    pub(super) fn slots(&self) -> Vec<(&str, &str, *const Rule)> {
        let mut slots = Vec::new();
        for node in self.of_kind.values() {
            let owner = self.rules[*node].name.as_str();
            self.collect_slots(owner, &self.rules[*node].rule, None, &mut slots);
        }
        slots
    }

    fn collect_slots<'g>(
        &'g self,
        owner: &'g str,
        rule: &'g Rule,
        label: Option<&'g str>,
        out: &mut Vec<(&'g str, &'g str, *const Rule)>,
    ) {
        match rule {
            Rule::Labeled { label, rule } => self.collect_slots(owner, rule, Some(label), out),
            Rule::Node(node) => {
                out.push((owner, label.unwrap_or(&self.rules[*node].name), rule));
            }
            Rule::Token(_) => {}
            Rule::Seq(rules) | Rule::Alt(rules) => {
                for rule in rules {
                    self.collect_slots(owner, rule, label, out);
                }
            }
            Rule::Opt(rule) | Rule::Rep(rule) => self.collect_slots(owner, rule, label, out),
        }
    }
}

/// What is still to match, innermost first.
struct Goals<'g, 'r> {
    head: Goal<'g>,
    rest: Option<&'r Goals<'g, 'r>>,
}

#[derive(Copy, Clone)]
enum Goal<'g> {
    Rule(&'g Rule, Option<&'g str>),
    All(&'g [Rule], Option<&'g str>),
    /// Another round of a repetition whose last round started at the index.
    Again(&'g Rule, Option<&'g str>, usize),
}

/// The kind a rule name stands for: `ClassDecl` is `CLASS_DECL`.
fn kind_name(rule: &str) -> String {
    let mut kind = String::new();
    for (index, c) in rule.chars().enumerate() {
        if c.is_ascii_uppercase() && index != 0 {
            kind.push('_');
        }
        kind.push(c.to_ascii_uppercase());
    }
    kind
}

fn collect_kinds(
    rules: &Grammar,
    declared: &BTreeMap<String, SyntaxKind>,
    of_kind: &BTreeMap<SyntaxKind, Node>,
    node: Node,
    kinds: &mut BTreeMap<Node, BTreeSet<SyntaxKind>>,
) -> BTreeSet<SyntaxKind> {
    if let Some(found) = kinds.get(&node) {
        return found.clone();
    }
    let found = match declared
        .get(kind_name(&rules[node].name).as_str())
        .filter(|kind| of_kind.contains_key(kind))
    {
        Some(kind) => BTreeSet::from([*kind]),
        None => {
            let Rule::Alt(rules_of) = &rules[node].rule else {
                panic!("{} has no kind and is no alternation", rules[node].name)
            };
            rules_of
                .iter()
                .flat_map(|rule| {
                    let Rule::Node(inner) = rule else {
                        panic!("{} mixes nodes and tokens", rules[node].name)
                    };
                    collect_kinds(rules, declared, of_kind, *inner, kinds)
                })
                .collect()
        }
    };
    kinds.insert(node, found.clone());
    found
}

/// Whether `child` is the token the grammar writes as `lexeme`: by its text,
/// or by its kind for a class of tokens such as `int_literal`.
pub(super) fn is_token(child: &SyntaxElement, lexeme: &str) -> bool {
    child.as_token().is_some_and(|token| {
        token.text() == lexeme || format!("{:?}", token.kind()) == lexeme.to_ascii_uppercase()
    })
}

/// Whether `child` is the `suspend` ahead of a nullable type in parentheses,
/// which the rules don't list.
fn is_suspend_of_nullable_type(child: &SyntaxElement) -> bool {
    child
        .as_token()
        .is_some_and(|token| token.text() == "suspend")
        && std::iter::successors(child.next_sibling_or_token(), |next| {
            next.next_sibling_or_token()
        })
        .find(|next| !next.kind().is_trivia())
        .is_some_and(|next| next.kind() == SyntaxKind::KT_NULLABLE_TYPE)
}
