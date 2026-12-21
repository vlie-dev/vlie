// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Rust source emission: classifying grammar nodes into structs and enums and
//! writing the typed AST source for one grammar.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use anyhow::Result;
use ungrammar::{Grammar, Node, Rule};

use super::accessors::{AccKind, Accessor, lower_tokens, pascal, plan_accessors, token_method};
use super::token_kind_for;

/// Mapping from ungram node name to SyntaxKind variant name.
/// Must be kept in sync with `vlie_common::SyntaxKind`.
fn node_to_kind(name: &str) -> String {
    // Convert PascalCase to SCREAMING_SNAKE_CASE
    let mut result = String::new();
    for (i, ch) in name.chars().enumerate() {
        if ch.is_uppercase() && i > 0 {
            result.push('_');
        }
        result.push(ch.to_ascii_uppercase());
    }
    result
}

/// Classify nodes into structs (concrete nodes) vs enums (alternation-only nodes).
fn classify_nodes(grammar: &Grammar, declared_kinds: &BTreeSet<String>) -> (Vec<Node>, Vec<Node>) {
    let mut structs = Vec::new();
    let mut enums = Vec::new();

    for node in grammar.iter() {
        let data = &grammar[node];
        if is_enum_node(&data.rule) && !declared_kinds.contains(&node_to_kind(&data.name)) {
            enums.push(node);
        } else {
            structs.push(node);
        }
    }

    (structs, enums)
}

/// A node's rule is a "pure alternation" if it is an alternation of bare node
/// references (`A | B | C`). Such a rule is only generated as an enum when the node
/// has no `SyntaxKind` of its own — see `classify_nodes`. A node that *does* have a
/// kind (e.g. `TYPE_ARG`, `KT_WHEN_CONDITION`) is a real wrapper the parser produces
/// and must be a struct, even though its rule looks like an alternation.
fn is_enum_node(rule: &Rule) -> bool {
    match rule {
        Rule::Alt(alts) => alts.iter().all(|alt| matches!(alt, Rule::Node(_))),
        _ => false,
    }
}

/// Extract the alternation variants from an enum node's rule.
fn enum_variants(_grammar: &Grammar, rule: &Rule) -> Vec<Node> {
    match rule {
        Rule::Alt(alts) => alts
            .iter()
            .filter_map(|alt| match alt {
                Rule::Node(n) => Some(*n),
                _ => None,
            })
            .collect(),
        _ => vec![],
    }
}

pub(super) fn generate(
    grammar: &Grammar,
    source_path: &str,
    declared_kinds: &BTreeSet<String>,
    token_map: &[(String, String, u32)],
    is_kotlin: bool,
) -> Result<String> {
    let (struct_nodes, enum_nodes) = classify_nodes(grammar, declared_kinds);

    // Build set of enum node ids for quick lookup
    let enum_set: BTreeSet<Node> = enum_nodes.iter().copied().collect();

    // Collect all concrete SyntaxKind names for a given node (recursing through enums)
    fn collect_kinds(
        grammar: &Grammar,
        node: Node,
        enum_set: &BTreeSet<Node>,
        out: &mut Vec<String>,
    ) {
        if enum_set.contains(&node) {
            let variants = enum_variants(grammar, &grammar[node].rule);
            for v in variants {
                collect_kinds(grammar, v, enum_set, out);
            }
        } else {
            out.push(node_to_kind(&grammar[node].name));
        }
    }

    use std::collections::BTreeMap;

    // Plan accessors for every struct node, then derive shared `Has*` traits:
    // any (method, type, cardinality) signature present on >= 2 nodes becomes a
    // trait with a default method (rust-analyzer's HasName/HasModifiers pattern),
    // letting polymorphic consumer code stay generic and typed.
    let plans: Vec<Vec<Accessor>> = struct_nodes
        .iter()
        .map(|&n| plan_accessors(grammar, &grammar[n].rule))
        .collect();

    let mut sig_nodes: BTreeMap<(String, String, bool), usize> = BTreeMap::new();
    for accs in &plans {
        for a in accs {
            let is_children = match a.kind {
                AccKind::Children => true,
                AccKind::Child => false,
                AccKind::Nth(_) => continue,
            };
            *sig_nodes
                .entry((a.method.clone(), a.ty.clone(), is_children))
                .or_default() += 1;
        }
    }
    // One trait per method name — the most widely shared signature wins.
    let mut best_for_method: BTreeMap<String, (String, bool, usize)> = BTreeMap::new();
    for ((method, ty, is_children), count) in &sig_nodes {
        if *count < 2 {
            continue;
        }
        let e = best_for_method
            .entry(method.clone())
            .or_insert((ty.clone(), *is_children, 0));
        if *count > e.2 {
            *e = (ty.clone(), *is_children, *count);
        }
    }
    // (method, ty, is_children) -> trait name, and the reverse for emission.
    let mut trait_of: BTreeMap<(String, String, bool), String> = BTreeMap::new();
    let mut traits: BTreeMap<String, (String, String, bool)> = BTreeMap::new();
    for (method, (ty, is_children, _)) in &best_for_method {
        let tname = format!("Has{}", pascal(method));
        trait_of.insert((method.clone(), ty.clone(), *is_children), tname.clone());
        traits.insert(tname, (method.clone(), ty.clone(), *is_children));
    }

    let mut buf = String::with_capacity(32 * 1024);

    // File header
    writeln!(buf, "// SPDX-FileCopyrightText: 2026 Vlie Development Team")?;
    writeln!(buf, "// SPDX-License-Identifier: Apache-2.0\n")?;
    writeln!(buf, "//! Generated by `cargo xtask codegen`. DO NOT EDIT.")?;
    writeln!(buf, "//!")?;
    writeln!(buf, "//! Source: {source_path}")?;
    writeln!(buf)?;
    writeln!(buf, "use vlie_common::SyntaxKind;")?;
    writeln!(buf)?;
    writeln!(
        buf,
        "use crate::parser::{{support, AstNode, SyntaxNode, SyntaxToken}};"
    )?;
    writeln!(buf)?;

    // Shared accessor traits (sorted for stable output).
    for (tname, (method, ty, is_children)) in &traits {
        let slot = if *is_children { "children" } else { "child" };
        writeln!(buf, "/// Nodes that have `{method}` {slot}.")?;
        writeln!(buf, "pub trait {tname}: AstNode {{")?;
        if *is_children {
            writeln!(
                buf,
                "    fn {method}(&self) -> support::AstChildren<{ty}> {{"
            )?;
            writeln!(buf, "        support::children(self.syntax())")?;
        } else {
            writeln!(buf, "    fn {method}(&self) -> Option<{ty}> {{")?;
            writeln!(buf, "        support::child(self.syntax())")?;
        }
        writeln!(buf, "    }}")?;
        writeln!(buf, "}}")?;
        writeln!(buf)?;
    }

    // Generate structs
    for (i, &node) in struct_nodes.iter().enumerate() {
        let data = &grammar[node];
        let name = &data.name;
        let kind = node_to_kind(name);

        writeln!(buf, "/// `{name}` node.")?;
        writeln!(buf, "#[derive(Debug, Clone, PartialEq, Eq, Hash)]")?;
        writeln!(buf, "pub struct {name} {{")?;
        writeln!(buf, "    pub(crate) syntax: SyntaxNode,")?;
        writeln!(buf, "}}")?;
        writeln!(buf)?;
        writeln!(buf, "impl AstNode for {name} {{")?;
        writeln!(buf, "    fn cast(node: SyntaxNode) -> Option<Self> {{")?;
        writeln!(buf, "        if node.kind() == SyntaxKind::{kind} {{")?;
        writeln!(buf, "            Some(Self {{ syntax: node }})")?;
        writeln!(buf, "        }} else {{")?;
        writeln!(buf, "            None")?;
        writeln!(buf, "        }}")?;
        writeln!(buf, "    }}")?;
        writeln!(buf)?;
        writeln!(buf, "    fn can_cast(kind: SyntaxKind) -> bool {{")?;
        writeln!(buf, "        kind == SyntaxKind::{kind}")?;
        writeln!(buf, "    }}")?;
        writeln!(buf)?;
        writeln!(buf, "    fn syntax(&self) -> &SyntaxNode {{")?;
        writeln!(buf, "        &self.syntax")?;
        writeln!(buf, "    }}")?;
        writeln!(buf, "}}")?;
        writeln!(buf)?;

        // Typed child accessors: inherent methods for node-unique children,
        // empty trait impls for shared ones.
        let accs = &plans[i];
        let mut inherent: Vec<&Accessor> = Vec::new();
        let mut impl_traits: BTreeSet<&str> = BTreeSet::new();
        for a in accs {
            let key = match a.kind {
                AccKind::Children => Some((a.method.clone(), a.ty.clone(), true)),
                AccKind::Child => Some((a.method.clone(), a.ty.clone(), false)),
                AccKind::Nth(_) => None,
            };
            match key.and_then(|k| trait_of.get(&k)) {
                Some(t) => {
                    impl_traits.insert(t.as_str());
                }
                None => inherent.push(a),
            }
        }
        if !inherent.is_empty() {
            writeln!(buf, "impl {name} {{")?;
            for a in inherent {
                let (m, ty) = (&a.method, &a.ty);
                match &a.kind {
                    AccKind::Children => {
                        writeln!(
                            buf,
                            "    pub fn {m}(&self) -> support::AstChildren<{ty}> {{"
                        )?;
                        writeln!(buf, "        support::children(&self.syntax)")?;
                        writeln!(buf, "    }}")?;
                    }
                    AccKind::Child => {
                        writeln!(buf, "    pub fn {m}(&self) -> Option<{ty}> {{")?;
                        writeln!(buf, "        support::child(&self.syntax)")?;
                        writeln!(buf, "    }}")?;
                    }
                    AccKind::Nth(n) => {
                        writeln!(buf, "    pub fn {m}(&self) -> Option<{ty}> {{")?;
                        writeln!(buf, "        support::children(&self.syntax).nth({n})")?;
                        writeln!(buf, "    }}")?;
                    }
                }
            }
            writeln!(buf, "}}")?;
            writeln!(buf)?;
        }
        for t in &impl_traits {
            writeln!(buf, "impl {t} for {name} {{}}")?;
        }
        if !impl_traits.is_empty() {
            writeln!(buf)?;
        }

        // Token accessors: keyword / punctuation tokens the node directly
        // contains. A *keyword* always gets an accessor — it is a presence flag
        // (`modifier_list.abstract_token().is_some()`), and a duplicate keyword is
        // an error the first occurrence still reveals. Punctuation only gets an
        // accessor when it occurs exactly once: a repeated separator (`,` in a
        // list, the two `;` of a C-style `for`, the `[]` of `Dimensions`) would
        // expose just the first of many, which is misleading.
        let mut tokens = Vec::new();
        lower_tokens(grammar, &data.rule, false, &mut tokens);
        let mut kind_count: BTreeMap<&str, usize> = BTreeMap::new();
        let mut kind_repeated: BTreeMap<&str, bool> = BTreeMap::new();
        for (lex, repeated) in &tokens {
            if let Some(kind) = token_kind_for(token_map, lex, is_kotlin) {
                *kind_count.entry(kind).or_default() += 1;
                *kind_repeated.entry(kind).or_default() |= *repeated;
            }
        }
        let mut token_methods: Vec<(String, &str)> = Vec::new();
        let mut seen_token_kinds: BTreeSet<&str> = BTreeSet::new();
        let node_methods: BTreeSet<&str> = accs.iter().map(|a| a.method.as_str()).collect();
        for (lex, _) in &tokens {
            if let Some(kind) = token_kind_for(token_map, lex, is_kotlin)
                && (kind.ends_with("_KW") || (kind_count[kind] == 1 && !kind_repeated[kind]))
                && seen_token_kinds.insert(kind)
            {
                let method = token_method(kind);
                if !node_methods.contains(method.as_str()) {
                    token_methods.push((method, kind));
                }
            }
        }
        if !token_methods.is_empty() {
            writeln!(buf, "impl {name} {{")?;
            for (method, kind) in &token_methods {
                writeln!(buf, "    pub fn {method}(&self) -> Option<SyntaxToken> {{")?;
                writeln!(
                    buf,
                    "        support::token(&self.syntax, SyntaxKind::{kind})"
                )?;
                writeln!(buf, "    }}")?;
            }
            writeln!(buf, "}}")?;
            writeln!(buf)?;
        }
    }

    // Generate enums
    for &node in &enum_nodes {
        let data = &grammar[node];
        let name = &data.name;
        let variants = enum_variants(grammar, &data.rule);

        writeln!(buf, "/// `{name}` alternation.")?;
        writeln!(buf, "#[derive(Debug, Clone, PartialEq, Eq, Hash)]")?;
        writeln!(buf, "pub enum {name} {{")?;
        for &variant in &variants {
            let variant_name = &grammar[variant].name;
            writeln!(buf, "    {variant_name}({variant_name}),")?;
        }
        writeln!(buf, "}}")?;
        writeln!(buf)?;

        // AstNode impl for enum
        writeln!(buf, "impl AstNode for {name} {{")?;
        writeln!(buf, "    fn cast(node: SyntaxNode) -> Option<Self> {{")?;
        for (i, &variant) in variants.iter().enumerate() {
            let variant_name = &grammar[variant].name;
            let arg = if i + 1 == variants.len() {
                "node"
            } else {
                "node.clone()"
            };
            writeln!(
                buf,
                "        if let Some(v) = {variant_name}::cast({arg}) {{"
            )?;
            writeln!(buf, "            return Some(Self::{variant_name}(v));")?;
            writeln!(buf, "        }}")?;
        }
        writeln!(buf, "        None")?;
        writeln!(buf, "    }}")?;
        writeln!(buf)?;
        writeln!(buf, "    fn can_cast(kind: SyntaxKind) -> bool {{")?;
        let mut all_kinds = Vec::new();
        for &variant in &variants {
            collect_kinds(grammar, variant, &enum_set, &mut all_kinds);
        }
        // Deduplicate (preserving order) to avoid unreachable-pattern warnings
        let mut seen = BTreeSet::new();
        all_kinds.retain(|k| seen.insert(k.clone()));
        if all_kinds.len() <= 3 {
            write!(buf, "        matches!(kind, ")?;
            for (i, kind) in all_kinds.iter().enumerate() {
                if i > 0 {
                    write!(buf, " | ")?;
                }
                write!(buf, "SyntaxKind::{kind}")?;
            }
            writeln!(buf, ")")?;
        } else {
            writeln!(buf, "        matches!(")?;
            writeln!(buf, "            kind,")?;
            for (i, kind) in all_kinds.iter().enumerate() {
                if i == 0 {
                    writeln!(buf, "            SyntaxKind::{kind}")?;
                } else {
                    writeln!(buf, "                | SyntaxKind::{kind}")?;
                }
            }
            writeln!(buf, "        )")?;
        }
        writeln!(buf, "    }}")?;
        writeln!(buf)?;
        writeln!(buf, "    fn syntax(&self) -> &SyntaxNode {{")?;
        writeln!(buf, "        match self {{")?;
        for &variant in &variants {
            let variant_name = &grammar[variant].name;
            writeln!(buf, "            Self::{variant_name}(v) => v.syntax(),")?;
        }
        writeln!(buf, "        }}")?;
        writeln!(buf, "    }}")?;
        writeln!(buf, "}}")?;
        writeln!(buf)?;
    }

    // Trim trailing whitespace
    let buf = buf.trim_end().to_string() + "\n";

    Ok(buf)
}
