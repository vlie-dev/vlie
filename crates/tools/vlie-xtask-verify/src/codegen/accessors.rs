// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Accessor planning: lowering a node's rule into its slots and deciding which
//! typed accessor methods the node gets, and how each finds its child.

use std::collections::BTreeSet;

use anyhow::{Result, bail};
use ungrammar::{Grammar, Node, Rule};

use super::naming::{child_method, node_to_kind, token_method, word_method};
use super::tokens::{Kinds, Language, Token};

/// A typed child accessor of a node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Accessor {
    pub method: String,
    /// The slot's name in the grammar: its label, or its node type.
    pub slot: String,
    /// The node type of the child.
    pub ty: String,
    /// Whether the accessor gives every child of the slot or the only one.
    pub many: bool,
    /// How the accessor tells its children from those of other slots; `None`
    /// when no other slot of the node can hold a child of the type.
    pub place: Option<Place>,
}

/// The place of a slot among the slots of a node that hold the same kinds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub index: usize,
    pub slots: Vec<PlacedSlot>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedSlot {
    pub ty: String,
    pub many: bool,
    /// The kinds of the children that only stand behind this slot, and so end
    /// it.
    pub ends: BTreeSet<String>,
    /// The kinds of the node's other children, for a slot that always has a
    /// child but not always an end. A child of a kind that the rule doesn't
    /// name then stands in the place of the slot's.
    pub others: Option<BTreeSet<String>>,
}

/// An accessor of a token of a node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenAccessor {
    pub method: String,
    pub token: Token,
    /// The token's text in the grammar.
    pub text: String,
}

/// A `?`, a `*` or an alternation around an element of a rule.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Step {
    /// The number of the operator in the rule.
    operator: usize,
    /// Which of its alternatives the element is in.
    alternative: usize,
    /// Whether it's a `*`.
    repeats: bool,
}

/// An element of a rule, in source order.
#[derive(Debug)]
struct Element {
    /// The operators around the element, outermost first.
    path: Vec<Step>,
    what: What,
}

impl Element {
    fn is_repeated(&self) -> bool {
        self.path.iter().any(|step| step.repeats)
    }

    /// The path of the outermost `*` around the element.
    fn repetition(&self) -> Option<&[Step]> {
        let outermost = self.path.iter().position(|step| step.repeats)?;
        Some(&self.path[..=outermost])
    }

    fn is_in(&self, path: &[Step]) -> bool {
        self.path.starts_with(path)
    }
}

#[derive(Debug)]
enum What {
    /// A child of this type under this slot name.
    Slot {
        name: String,
        ty: String,
        kinds: BTreeSet<String>,
    },
    /// One of these tokens.
    Token(Vec<(String, Token)>),
}

/// A slot with all the places the rule names it in.
#[derive(Debug)]
struct Slot<'a> {
    name: &'a str,
    ty: &'a str,
    kinds: &'a BTreeSet<String>,
    many: bool,
    /// The indices of its elements.
    at: Vec<usize>,
}

impl Slot<'_> {
    /// Whether the rule always gives the node one child for the slot.
    fn is_fixed(&self, elements: &[Element]) -> bool {
        !self.many && matches!(self.at[..], [only] if elements[only].path.is_empty())
    }

    fn overlaps(&self, other: &Self) -> bool {
        !self.kinds.is_disjoint(other.kinds)
    }

    /// Whether the element stands between the first and the last child of the
    /// slot in some node.
    fn spans(&self, at: usize, elements: &[Element]) -> bool {
        (self.first()..=self.last()).contains(&at)
            || self.at.iter().any(|&own| {
                elements[own]
                    .repetition()
                    .is_some_and(|repetition| elements[at].is_in(repetition))
            })
    }

    fn first(&self) -> usize {
        self.at[0]
    }

    fn last(&self) -> usize {
        self.at[self.at.len() - 1]
    }
}

/// The accessors a node gets.
#[derive(Debug)]
pub struct Plan {
    pub children: Vec<Accessor>,
    pub tokens: Vec<TokenAccessor>,
}

/// Lowers rules, with what the names in them stand for.
pub struct Planner<'a> {
    pub grammar: &'a Grammar,
    pub kinds: &'a Kinds,
    pub language: Language,
}

impl Planner<'_> {
    /// Plans the accessors of the node `node`.
    ///
    /// Each slot gets one accessor. Fails when the rule doesn't tell two slots
    /// apart that can hold the same kind of child, so that no accessor returns
    /// the child of another slot.
    ///
    /// # Errors
    /// Reports a grammar rule that cannot be represented by its
    /// accessor plan.
    pub fn plan(&self, node: Node) -> Result<Plan> {
        let mut elements = Vec::new();
        let mut operators = 0;
        self.lower(
            &self.grammar[node].rule,
            None,
            &[],
            &mut operators,
            &mut elements,
        )?;
        let slots = collect_slots(&elements)?;
        let mut children = Vec::new();
        for slot in &slots {
            children.push(Accessor {
                method: child_method(slot.name, slot.many),
                slot: slot.name.to_owned(),
                ty: slot.ty.to_owned(),
                many: slot.many,
                place: place(slot, &slots, &elements)?,
            });
        }
        let tokens = token_accessors(&elements);
        let mut methods = BTreeSet::new();
        for method in children
            .iter()
            .map(|child| &child.method)
            .chain(tokens.iter().map(|token| &token.method))
        {
            if !methods.insert(method) {
                bail!("two accessors are named `{method}`; label one of the slots");
            }
        }
        Ok(Plan { children, tokens })
    }

    /// The kinds a node name stands for: its own, or those of its
    /// alternatives. A group cycle cannot have a finite Rust enum layout.
    pub(super) fn kinds_of(&self, node: Node) -> Result<BTreeSet<String>> {
        let kind = node_to_kind(&self.grammar[node].name);
        if self.kinds.is_declared(&kind) {
            return Ok(BTreeSet::from([kind]));
        }
        let mut pending = vec![(node, false)];
        let mut active = BTreeSet::new();
        let mut completed = BTreeSet::new();
        let mut kinds = BTreeSet::new();
        while let Some((node, leaving)) = pending.pop() {
            if leaving {
                active.remove(&node);
                completed.insert(node);
                continue;
            }
            if completed.contains(&node) {
                continue;
            }
            let data = &self.grammar[node];
            let kind = node_to_kind(&data.name);
            if self.kinds.is_declared(&kind) {
                kinds.insert(kind);
                continue;
            }
            if !active.insert(node) {
                bail!("cyclic syntax grouping through `{}`", data.name);
            }
            pending.push((node, true));
            pending.extend(
                group_variants(self.grammar, node)?
                    .into_iter()
                    .map(|child| (child, false)),
            );
        }
        Ok(kinds)
    }

    /// Walks a rule body and collects its elements in source order. A label
    /// names the nodes under it, also through `?`, `*` and alternatives; a
    /// sequence has no single target and drops it.
    fn lower(
        &self,
        rule: &Rule,
        label: Option<&str>,
        path: &[Step],
        operators: &mut usize,
        out: &mut Vec<Element>,
    ) -> Result<()> {
        match rule {
            Rule::Labeled { label, rule } => {
                self.lower(rule, Some(label), path, operators, out)?;
            }
            Rule::Node(node) => {
                let ty = self.grammar[*node].name.clone();
                out.push(Element {
                    path: path.to_vec(),
                    what: What::Slot {
                        name: label.unwrap_or(&ty).to_owned(),
                        kinds: self.kinds_of(*node)?,
                        ty,
                    },
                });
            }
            Rule::Token(_) => out.push(Element {
                path: path.to_vec(),
                what: What::Token(self.tokens([rule])?),
            }),
            Rule::Opt(inner) | Rule::Rep(inner) => {
                let path = extend(path, *operators, 0, matches!(rule, Rule::Rep(_)));
                *operators += 1;
                self.lower(inner, label, &path, operators, out)?;
            }
            Rule::Seq(rules) => {
                for rule in rules {
                    self.lower(rule, None, path, operators, out)?;
                }
            }
            // One of several tokens always stands there.
            Rule::Alt(rules) if rules.iter().all(|rule| matches!(rule, Rule::Token(_))) => {
                out.push(Element {
                    path: path.to_vec(),
                    what: What::Token(self.tokens(rules)?),
                });
            }
            Rule::Alt(rules) => {
                let operator = *operators;
                *operators += 1;
                for (alternative, rule) in rules.iter().enumerate() {
                    let path = extend(path, operator, alternative, false);
                    self.lower(rule, label, &path, operators, out)?;
                }
            }
        }
        Ok(())
    }

    fn tokens<'r>(
        &self,
        rules: impl IntoIterator<Item = &'r Rule>,
    ) -> Result<Vec<(String, Token)>> {
        let mut tokens = Vec::new();
        for rule in rules {
            if let Rule::Token(token) = rule {
                let text = self.grammar[*token].name.clone();
                let token = self.kinds.token(&text, self.language)?;
                tokens.push((text, token));
            }
        }
        Ok(tokens)
    }
}

fn extend(path: &[Step], operator: usize, alternative: usize, repeats: bool) -> Vec<Step> {
    let mut path = path.to_vec();
    path.push(Step {
        operator,
        alternative,
        repeats,
    });
    path
}

/// Whether two elements are in different alternatives, so that no node has
/// both.
fn are_exclusive(a: &Element, b: &Element) -> bool {
    a.path
        .iter()
        .zip(&b.path)
        .find(|(a, b)| a != b)
        .is_some_and(|(a, b)| a.operator == b.operator)
}

/// Joins the slot elements of one name. A slot is a list when a `*` repeats it
/// or when one alternative names it twice.
fn collect_slots(elements: &[Element]) -> Result<Vec<Slot<'_>>> {
    let mut slots: Vec<Slot<'_>> = Vec::new();
    for (index, element) in elements.iter().enumerate() {
        let What::Slot { name, ty, kinds } = &element.what else {
            continue;
        };
        let Some(slot) = slots.iter_mut().find(|slot| slot.name == name) else {
            slots.push(Slot {
                name,
                ty,
                kinds,
                many: element.is_repeated(),
                at: vec![index],
            });
            continue;
        };
        if slot.ty != ty {
            bail!("`{name}` is the name of a `{}` and of a `{ty}`", slot.ty);
        }
        slot.many |= element.is_repeated()
            || slot
                .at
                .iter()
                .any(|&other| !are_exclusive(&elements[other], element));
        slot.at.push(index);
    }
    Ok(slots)
}

/// Finds how to tell the children of `target` from those of the other slots
/// that hold the same kinds.
///
/// The slots stand in a fixed order. A child fills the first slot that takes
/// its kind and isn't filled yet, so a slot that can be absent or repeated needs
/// a token or a node behind it that says that it is over. One that every node
/// fills is over with its child, whatever kind that has.
fn place(target: &Slot<'_>, slots: &[Slot<'_>], elements: &[Element]) -> Result<Option<Place>> {
    let mut group: Vec<&Slot<'_>> = slots.iter().filter(|slot| slot.overlaps(target)).collect();
    if group.len() == 1 {
        return Ok(None);
    }
    group.sort_by_key(|slot| slot.first());
    let mut placed = Vec::new();
    for (index, slot) in group.iter().enumerate() {
        let mut others = None;
        let ends = match group.get(index + 1) {
            Some(next) if slot.last() < next.first() => {
                let entries = entries(next, elements);
                let is_over = |ends: &Ends| {
                    entries.iter().all(|&at| {
                        ends.guards
                            .iter()
                            .any(|&guard| guard < at && elements[at].is_in(&elements[guard].path))
                    })
                };
                let mut ends = ends_of(&group, index, elements, false);
                if !is_over(&ends) {
                    ends = ends_of(&group, index, elements, true);
                }
                if !is_over(&ends) && slot.is_fixed(elements) {
                    others = Some(others_of(slot, slots));
                } else if !is_over(&ends) {
                    bail!(
                        "nothing tells `{}` from `{}`: a token between them has to come with \
                         every `{}`",
                        slot.name,
                        next.name,
                        next.name
                    );
                }
                ends.kinds
            }
            Some(next) => bail!(
                "`{}` and `{}` hold the same kinds and stand among each other",
                slot.name,
                next.name
            ),
            None => BTreeSet::new(),
        };
        placed.push(PlacedSlot {
            ty: slot.ty.to_owned(),
            many: slot.many,
            ends,
            others,
        });
    }
    let index = group
        .iter()
        .position(|slot| slot.name == target.name)
        .unwrap_or_default();
    Ok(Some(Place {
        index,
        slots: placed,
    }))
}

/// The elements a slot can start with: those that a node can have without an
/// earlier one. In `(',' b:E)? (';' b:E)?` that is each of the two.
fn entries(slot: &Slot<'_>, elements: &[Element]) -> Vec<usize> {
    let comes_with = |at: usize, earlier: usize| elements[at].is_in(&elements[earlier].path);
    slot.at
        .iter()
        .enumerate()
        .filter(|&(index, &at)| {
            !slot.at[..index]
                .iter()
                .any(|&earlier| comes_with(at, earlier))
        })
        .map(|(_, &at)| at)
        .collect()
}

/// The kinds of the children that have another slot than `slot`.
fn others_of(slot: &Slot<'_>, slots: &[Slot<'_>]) -> BTreeSet<String> {
    slots
        .iter()
        .flat_map(|other| other.kinds)
        .filter(|kind| !slot.kinds.contains(*kind))
        .cloned()
        .collect()
}

/// What stands between a slot and the next one of its group.
struct Ends {
    /// The kinds that end the slot.
    kinds: BTreeSet<String>,
    /// The elements that have one of these kinds only.
    guards: Vec<usize>,
}

/// Collects what ends the slot `index` of `group`: the kinds between it and the
/// next slot that a child ahead of or in an earlier slot can't have. The nodes
/// between them count only with `nodes`: a node can be missing or stand in an
/// `ERROR` node where a token is there.
fn ends_of(group: &[&Slot<'_>], index: usize, elements: &[Element], nodes: bool) -> Ends {
    let gap = |index: usize| {
        let entries = entries(group[index + 1], elements);
        group[index].last() + 1..entries.last().map_or(0, |&last| last)
    };
    let has = |at: usize, kind: &str| element_kinds(&elements[at]).contains(kind);
    let is_unique = |kind: &str| {
        let is_earlier = |at: usize| {
            at < group[0].first() || group[..=index].iter().any(|slot| slot.spans(at, elements))
        };
        !(0..elements.len()).any(|at| has(at, kind) && is_earlier(at))
            && (0..index).all(|earlier| {
                let mut same = gap(earlier).filter(|&at| has(at, kind));
                same.next()
                    .is_none_or(|at| elements[at].path.is_empty() && same.next().is_none())
            })
    };
    let in_group = |at: usize| {
        let kinds = element_kinds(&elements[at]);
        group
            .iter()
            .any(|slot| kinds.iter().any(|kind| slot.kinds.contains(*kind)))
    };
    let mut ends = Ends {
        kinds: BTreeSet::new(),
        guards: Vec::new(),
    };
    for at in gap(index) {
        if in_group(at) || !(nodes || matches!(elements[at].what, What::Token(_))) {
            continue;
        }
        let kinds = element_kinds(&elements[at]);
        if kinds.iter().all(|kind| is_unique(kind)) {
            ends.kinds.extend(kinds.into_iter().map(str::to_owned));
            ends.guards.push(at);
        }
    }
    ends
}

fn element_kinds(element: &Element) -> BTreeSet<&str> {
    match &element.what {
        What::Slot { kinds, .. } => kinds.iter().map(String::as_str).collect(),
        What::Token(tokens) => tokens.iter().map(|(_, token)| token.kind()).collect(),
    }
}

/// The alternatives of a grouping node must all be nodes.
pub(super) fn group_variants(grammar: &Grammar, node: Node) -> Result<Vec<Node>> {
    let data = &grammar[node];
    let Rule::Alt(rules) = &data.rule else {
        bail!(
            "`{}` has no `SyntaxKind` and is no alternation of nodes",
            data.name
        );
    };
    rules
        .iter()
        .map(|rule| match rule {
            Rule::Node(variant) => Ok(*variant),
            _ => bail!(
                "`{}` has no `SyntaxKind` and an alternative that is no node",
                data.name
            ),
        })
        .collect()
}

/// Plans the token accessors of a node. A keyword always gets one: it tells
/// whether the node has the keyword, and the first of two still tells that.
/// Punctuation, and a class of tokens such as an identifier, gets one only when
/// a node has at most one: the first of several commas would mislead.
fn token_accessors(elements: &[Element]) -> Vec<TokenAccessor> {
    let mut accessors: Vec<TokenAccessor> = Vec::new();
    for element in elements {
        let What::Token(tokens) = &element.what else {
            continue;
        };
        for (text, token) in tokens {
            let is_known = accessors.iter().any(|accessor| accessor.token == *token);
            if is_known || !(token.is_keyword() || is_single(token.kind(), elements)) {
                continue;
            }
            accessors.push(TokenAccessor {
                method: match token {
                    Token::Kind(kind) => token_method(kind),
                    Token::Word(word) => word_method(word),
                },
                token: token.clone(),
                text: text.clone(),
            });
        }
    }
    accessors
}

/// Whether a node has at most one token of this kind.
fn is_single(kind: &str, elements: &[Element]) -> bool {
    let of_kind: Vec<&Element> = elements
        .iter()
        .filter(|element| match &element.what {
            What::Token(tokens) => tokens.iter().any(|(_, token)| token.kind() == kind),
            What::Slot { .. } => false,
        })
        .collect();
    of_kind.iter().enumerate().all(|(index, element)| {
        !element.is_repeated()
            && of_kind[index + 1..]
                .iter()
                .all(|other| are_exclusive(element, other))
    })
}
