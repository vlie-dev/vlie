// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Rust source emission: the typed AST of one grammar.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result};
use ungrammar::{Grammar, Node};

use super::accessors::{Accessor, Place, PlacedSlot, Plan, Planner, TokenAccessor};
use super::naming::{node_to_kind, pascal};
use super::tokens::{Kinds, Language, Token};

/// A node of the grammar that has a kind of its own, and its accessors.
pub struct NodeType {
    pub name: String,
    pub kind: String,
    pub plan: Plan,
}

/// A node of the grammar that only groups others.
pub struct Group {
    name: String,
    pub variants: Vec<String>,
    kinds: BTreeSet<String>,
}

/// What the accessor of a `Has*` trait returns: the method, the node type, and
/// whether it's a list.
pub type Signature = (String, String, bool);

/// The typed AST of one grammar.
pub struct Ast {
    pub nodes: Vec<NodeType>,
    pub groups: Vec<Group>,
    /// The name of the trait that provides each shared signature.
    pub traits: BTreeMap<Signature, String>,
}

/// The two generated Rust sources for a grammar.
pub struct Sources {
    /// Typed AST wrappers and accessors.
    pub ast: String,
    /// Table that invokes those accessors for the parser's fixtures.
    pub table: String,
}

impl Ast {
    /// Plans every node of `grammar`. A node whose name has a declared kind is
    /// one the parser builds, also when its rule is an alternation
    /// (`TYPE_ARG`); every other node must be an alternation of nodes.
    ///
    /// # Errors
    /// Reports a grammar whose node kinds or accessors are invalid.
    pub fn plan(grammar: &Grammar, kinds: &Kinds, language: Language) -> Result<Self> {
        let planner = Planner {
            grammar,
            kinds,
            language,
        };
        let mut nodes = Vec::new();
        let mut groups = Vec::new();
        for node in grammar.iter() {
            let data = &grammar[node];
            let kind = node_to_kind(&data.name);
            if kinds.is_declared(&kind) {
                nodes.push(NodeType {
                    name: data.name.clone(),
                    kind,
                    plan: planner
                        .plan(node)
                        .with_context(|| format!("in the rule of `{}`", data.name))?,
                });
            } else {
                groups.push(Group {
                    name: data.name.clone(),
                    variants: variants(grammar, node)?,
                    kinds: planner.kinds_of(node)?,
                });
            }
        }
        let traits = shared_signatures(&nodes);
        Ok(Self {
            nodes,
            groups,
            traits,
        })
    }

    /// Renders the AST and its accessor table from the same plan. Both
    /// sources still need to go through `rustfmt`.
    pub fn sources(&self, grammar_path: &str, module: &str) -> Sources {
        Sources {
            ast: self.module(grammar_path),
            table: self.table(grammar_path, module),
        }
    }

    /// Writes the module source. It still has to go through `rustfmt`.
    pub fn module(&self, grammar_path: &str) -> String {
        let mut out = header(grammar_path);
        out += "use vlie_syntax_kind::SyntaxKind;\n\n";
        out += "use vlie_syntax::parser::support::{self, Slot};\n";
        out += "use vlie_syntax::parser::{AstNode, SyntaxNode, SyntaxToken};\n\n";
        for (signature, name) in &self.traits {
            out += &trait_source(name, signature);
        }
        for node in &self.nodes {
            out += &self.node_source(node);
        }
        for group in &self.groups {
            out += &group_source(group);
        }
        out
    }

    /// Writes the struct of a node with its accessors: inherent methods, and an
    /// empty trait implementation for each shared one.
    fn node_source(&self, node: &NodeType) -> String {
        let NodeType { name, kind, plan } = node;
        let mut out = format!(
            "/// `{name}` node.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct {name} {{
    pub(crate) syntax: SyntaxNode,
}}

impl AstNode for {name} {{
    fn cast(node: SyntaxNode) -> Option<Self> {{
        if node.kind() == SyntaxKind::{kind} {{
            Some(Self {{ syntax: node }})
        }} else {{
            None
        }}
    }}

    fn can_cast(kind: SyntaxKind) -> bool {{
        kind == SyntaxKind::{kind}
    }}

    fn syntax(&self) -> &SyntaxNode {{
        &self.syntax
    }}
}}

"
        );
        let mut inherent = String::new();
        let mut traits = String::new();
        // Accessors with the same slots around theirs share one constant.
        let mut orders: Vec<&[PlacedSlot]> = Vec::new();
        for place in plan
            .children
            .iter()
            .filter_map(|child| child.place.as_ref())
        {
            if !orders.contains(&place.slots.as_slice()) {
                inherent += &slots_source(orders.len(), &place.slots);
                orders.push(&place.slots);
            }
        }
        for child in &plan.children {
            match signature(child).and_then(|signature| self.traits.get(&signature)) {
                Some(shared) => traits += &format!("impl {shared} for {name} {{}}\n"),
                None => inherent += &child_source(child, &orders),
            }
        }
        for token in &plan.tokens {
            inherent += &token_source(token);
        }
        if !inherent.is_empty() {
            out += &format!("impl {name} {{\n{inherent}}}\n\n");
        }
        if !traits.is_empty() {
            out += &traits;
            out.push('\n');
        }
        out
    }
}

/// The first lines of a generated file.
pub(super) fn header(grammar_path: &str) -> String {
    format!(
        "// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Generated by `cargo xtask codegen`. DO NOT EDIT.
//!
//! Source: {grammar_path}

"
    )
}

/// The names of the alternatives of a grouping node.
fn variants(grammar: &Grammar, node: Node) -> Result<Vec<String>> {
    Ok(super::accessors::group_variants(grammar, node)?
        .into_iter()
        .map(|variant| grammar[variant].name.clone())
        .collect())
}

/// The signature under which a trait can share the accessor. One that depends
/// on the slots of its node is no candidate.
fn signature(child: &Accessor) -> Option<Signature> {
    child
        .place
        .is_none()
        .then(|| (child.method.clone(), child.ty.clone(), child.many))
}

/// Finds the signatures that two or more nodes share, and names a `Has*` trait
/// for each. A method name has one trait: the most common signature takes it.
fn shared_signatures(nodes: &[NodeType]) -> BTreeMap<Signature, String> {
    let mut uses: BTreeMap<Signature, usize> = BTreeMap::new();
    for child in nodes.iter().flat_map(|node| &node.plan.children) {
        if let Some(signature) = signature(child) {
            *uses.entry(signature).or_default() += 1;
        }
    }
    let mut winners: BTreeMap<String, (Signature, usize)> = BTreeMap::new();
    for (signature, count) in uses.into_iter().filter(|(_, count)| *count > 1) {
        let winner = winners
            .entry(signature.0.clone())
            .or_insert_with(|| (signature.clone(), count));
        if count > winner.1 {
            *winner = (signature, count);
        }
    }
    winners
        .into_iter()
        .map(|(method, (signature, _))| (signature, format!("Has{}", pascal(&method))))
        .collect()
}

fn trait_source(name: &str, (method, ty, many): &Signature) -> String {
    let (slot, returns, helper) = if *many {
        (
            "children",
            format!("support::AstChildren<{ty}>"),
            "children",
        )
    } else {
        ("child", format!("Option<{ty}>"), "child")
    };
    format!(
        "/// Nodes that have `{method}` {slot}.
pub trait {name}: AstNode {{
    {}
    fn {method}(&self) -> {returns} {{
        support::{helper}(self.syntax())
    }}
}}

",
        child_doc(ty, *many, None)
    )
}

/// The documentation of a child accessor: what it returns, and what an error in
/// the source does to it. `slot` is the name of a slot that shares its node with
/// slots of the same kinds.
fn child_doc(ty: &str, many: bool, slot: Option<&str>) -> String {
    let place = slot.map_or_else(String::new, |slot| format!(" in the `{slot}` slot"));
    if many {
        format!(
            "/// The `{ty}` children{place}, in source order.
/// Leaves out a child that an error wrapped in an `ERROR` node."
        )
    } else {
        format!(
            "/// The `{ty}` child{place}.
/// `None` when it's absent, or when an error wrapped it in an `ERROR` node."
        )
    }
}

fn child_source(child: &Accessor, orders: &[&[PlacedSlot]]) -> String {
    let Accessor {
        method,
        slot,
        ty,
        many,
        place,
    } = child;
    let returns = if *many {
        format!("support::AstChildren<{ty}>")
    } else {
        format!("Option<{ty}>")
    };
    let helper = if *many { "children" } else { "child" };
    let body = match place {
        None => format!("support::{helper}(&self.syntax)"),
        Some(Place { index, slots }) => {
            let order = orders.iter().position(|order| *order == slots.as_slice());
            format!(
                "support::slot_{helper}(&self.syntax, {index}, Self::{})",
                slots_name(order.unwrap_or_default())
            )
        }
    };
    let doc = child_doc(ty, *many, place.as_ref().map(|_| slot.as_str()));
    format!("{doc}\npub fn {method}(&self) -> {returns} {{ {body} }}\n\n")
}

/// The name of the constant with the slots `order` of a node.
fn slots_name(order: usize) -> String {
    match order {
        0 => "SLOTS".to_owned(),
        _ => format!("SLOTS_{}", order + 1),
    }
}

fn slots_source(order: usize, slots: &[PlacedSlot]) -> String {
    let kinds = |kinds: &BTreeSet<String>| {
        let paths: Vec<String> = kinds
            .iter()
            .map(|kind| format!("SyntaxKind::{kind}"))
            .collect();
        paths.join(", ")
    };
    let slots: String = slots
        .iter()
        .map(|slot| {
            let others = slot.others.as_ref().map_or_else(
                || "None".to_owned(),
                |others| format!("Some(&[{}])", kinds(others)),
            );
            format!(
                "Slot {{ takes: {}::can_cast, many: {}, ends: &[{}], others: {others} }},",
                slot.ty,
                slot.many,
                kinds(&slot.ends)
            )
        })
        .collect();
    format!(
        "const {}: &'static [Slot] = &[{slots}];\n\n",
        slots_name(order)
    )
}

fn token_source(token: &TokenAccessor) -> String {
    let find = match &token.token {
        Token::Kind(kind) => format!("support::token(&self.syntax, SyntaxKind::{kind})"),
        Token::Word(word) => format!("support::word(&self.syntax, {word:?})"),
    };
    let text = &token.text;
    format!(
        "/// The first `{text}` token among the children. `None` without one.
pub fn {}(&self) -> Option<SyntaxToken> {{ {find} }}\n\n",
        token.method
    )
}

/// Writes the enum of a grouping node.
fn group_source(group: &Group) -> String {
    let Group {
        name,
        variants,
        kinds,
    } = group;
    let each = |line: &dyn Fn(&str) -> String| {
        variants
            .iter()
            .map(|variant| line(variant))
            .collect::<String>()
    };
    let declarations = each(&|variant| format!("{variant}({variant}),\n"));
    let casts = each(&|variant| {
        let node = if variants.last().is_some_and(|last| last == variant) {
            "node"
        } else {
            "node.clone()"
        };
        format!(
            "if let Some(v) = {variant}::cast({node}) {{
            return Some(Self::{variant}(v));
        }}\n"
        )
    });
    let syntax = each(&|variant| format!("Self::{variant}(v) => v.syntax(),\n"));
    let kinds: Vec<String> = kinds
        .iter()
        .map(|kind| format!("SyntaxKind::{kind}"))
        .collect();
    format!(
        "/// `{name}` alternation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum {name} {{
{declarations}}}

impl AstNode for {name} {{
    fn cast(node: SyntaxNode) -> Option<Self> {{
        {casts}None
    }}

    fn can_cast(kind: SyntaxKind) -> bool {{
        matches!(kind, {})
    }}

    fn syntax(&self) -> &SyntaxNode {{
        match self {{
{syntax}}}
    }}
}}

",
        kinds.join(" | ")
    )
}
