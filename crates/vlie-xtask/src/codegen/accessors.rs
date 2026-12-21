// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Accessor planning: lowering a node's ungram rule into its child fields and
//! deciding which typed accessor methods the node gets, and under what names.

use std::collections::BTreeSet;

use ungrammar::{Grammar, Rule};

/// Convert a PascalCase node name to a snake_case accessor stem.
fn to_snake(name: &str) -> String {
    let mut result = String::new();
    for (i, ch) in name.chars().enumerate() {
        if ch.is_uppercase() && i > 0 {
            result.push('_');
        }
        result.push(ch.to_ascii_lowercase());
    }
    result
}

/// Make a Rust-legal method name from a label/stem, avoiding keyword clashes.
fn sanitize_method(name: &str) -> String {
    match name {
        // `type` is escaped to `type_` (not `ty`) so the singular and the plural
        // `types()` share one stem — a consistent, predictable public API.
        "as" | "box" | "break" | "const" | "continue" | "crate" | "do" | "dyn" | "else"
        | "enum" | "extern" | "false" | "fn" | "for" | "if" | "impl" | "in" | "let" | "loop"
        | "match" | "mod" | "move" | "mut" | "pub" | "ref" | "return" | "self" | "static"
        | "struct" | "super" | "trait" | "true" | "type" | "union" | "unsafe" | "use" | "where"
        | "while" | "yield" | "async" | "await" => format!("{name}_"),
        _ => name.to_string(),
    }
}

/// Naive English pluralization, good enough for snake_case node stems.
fn pluralize(stem: &str) -> String {
    // consonant + `y` -> `ies` (entry -> entries); vowel + `y` keeps `y` (key -> keys).
    if let Some(prefix) = stem.strip_suffix('y')
        && prefix.chars().last().is_some_and(|c| !"aeiou".contains(c))
    {
        return format!("{prefix}ies");
    }
    // sibilants take `es` (class -> classes, box -> boxes, branch -> branches).
    if stem.ends_with('s')
        || stem.ends_with('x')
        || stem.ends_with('z')
        || stem.ends_with("ch")
        || stem.ends_with("sh")
    {
        return format!("{stem}es");
    }
    format!("{stem}s")
}

/// A node-typed child field extracted from a struct node's ungram rule.
struct AstField {
    /// Explicit `label:` from the grammar, if any.
    label: Option<String>,
    /// PascalCase node type the field casts to.
    ty: String,
    /// `true` for repetitions (`*`) — exposed as an iterator accessor.
    many: bool,
    /// `true` when the slot may be absent at runtime: wrapped in `?`, or
    /// contributed by an alternation branch (the chosen branch may omit it).
    /// An optional/repeated same-type slot shifts the runtime child index of
    /// every later same-type slot, so a static `nth` accessor after it is
    /// unreliable — see `plan_accessors`.
    optional: bool,
}

/// Walk a node's rule body collecting node-typed child fields, in source order.
///
/// Tokens yield no field. Alternations are MERGED: because branches are mutually
/// exclusive, a child type's effective multiplicity is the MAX across branches
/// (not the sum), and every alt-contributed child is marked `optional`. This lets
/// inline alternations (`instanceof (TypePattern | RecordPattern)`, annotation
/// `NameRef '=' Expr | Expr`) still expose typed accessors without over-counting.
fn lower_rule(
    grammar: &Grammar,
    rule: &Rule,
    label: Option<&str>,
    many: bool,
    optional: bool,
) -> Vec<AstField> {
    match rule {
        Rule::Labeled { label, rule } => lower_rule(grammar, rule, Some(label), many, optional),
        Rule::Node(n) => vec![AstField {
            label: label.map(str::to_string),
            ty: grammar[*n].name.clone(),
            many,
            optional,
        }],
        Rule::Opt(r) => lower_rule(grammar, r, label, many, true),
        Rule::Rep(r) => lower_rule(grammar, r, label, true, true),
        // A label on a sequence has no single target node; drop it and recurse.
        Rule::Seq(rs) => rs
            .iter()
            .flat_map(|r| lower_rule(grammar, r, None, many, optional))
            .collect(),
        Rule::Alt(branches) => {
            use std::collections::BTreeMap;
            // Per branch, count node occurrences by type; keep the max across
            // branches and OR the `many` flag. The alt's own label cannot map to a
            // single type, so branch nodes are lowered unlabeled (type-named).
            let mut max_count: BTreeMap<String, usize> = BTreeMap::new();
            let mut any_many: BTreeMap<String, bool> = BTreeMap::new();
            let mut order: Vec<String> = Vec::new();
            for branch in branches {
                let fields = lower_rule(grammar, branch, None, many, true);
                let mut branch_count: BTreeMap<&str, usize> = BTreeMap::new();
                let mut branch_many: BTreeMap<&str, bool> = BTreeMap::new();
                for f in &fields {
                    *branch_count.entry(f.ty.as_str()).or_default() += 1;
                    *branch_many.entry(f.ty.as_str()).or_default() |= f.many;
                }
                for (ty, count) in branch_count {
                    if !max_count.contains_key(ty) {
                        order.push(ty.to_string());
                    }
                    let e = max_count.entry(ty.to_string()).or_default();
                    *e = (*e).max(count);
                    *any_many.entry(ty.to_string()).or_default() |= branch_many[ty];
                }
            }
            let mut out = Vec::new();
            for ty in order {
                let count = max_count[&ty];
                let m = any_many[&ty];
                for _ in 0..count {
                    out.push(AstField {
                        label: None,
                        ty: ty.clone(),
                        many: m,
                        optional: true,
                    });
                }
            }
            out
        }
        Rule::Token(_) => Vec::new(),
    }
}

/// Collect token lexemes anywhere in a rule (including alternation branches like
/// `'val' | 'var'`, so both keywords get accessors). Each lexeme is paired with
/// `repeated = true` when it occurs under a `*`, so the caller can suppress a
/// token accessor that would point at only the first of many runtime tokens.
pub(super) fn lower_tokens(
    grammar: &Grammar,
    rule: &Rule,
    repeated: bool,
    out: &mut Vec<(String, bool)>,
) {
    match rule {
        Rule::Token(t) => out.push((grammar[*t].name.clone(), repeated)),
        Rule::Node(_) => {}
        Rule::Labeled { rule, .. } | Rule::Opt(rule) => lower_tokens(grammar, rule, repeated, out),
        Rule::Rep(rule) => lower_tokens(grammar, rule, true, out),
        Rule::Seq(rs) | Rule::Alt(rs) => {
            for r in rs {
                lower_tokens(grammar, r, repeated, out);
            }
        }
    }
}

/// Method name for a token accessor: `KT_VAL_KW`/`CLASS_KW` → `val_token` /
/// `class_token`; `STAR`/`IDENT` → `star_token` / `ident_token`.
pub(super) fn token_method(kind_name: &str) -> String {
    let base = match kind_name.strip_suffix("_KW") {
        Some(stem) => stem.strip_prefix("KT_").unwrap_or(stem),
        None => kind_name,
    };
    format!("{}_token", base.to_ascii_lowercase())
}

/// Strip a leading language prefix from an accessor stem so method names read
/// cleanly (`KtClassDecl::name()`, not `kt_name()`). The node *type* keeps its
/// prefix (`Option<KtName>`); only the method name is shortened.
fn strip_lang_prefix(stem: &str) -> &str {
    stem.strip_prefix("kt_").unwrap_or(stem)
}

/// Convert a snake_case stem to PascalCase (for `Has<Child>` trait names).
pub(super) fn pascal(snake: &str) -> String {
    let mut out = String::new();
    for part in snake.split('_') {
        let mut chars = part.chars();
        if let Some(c) = chars.next() {
            out.push(c.to_ascii_uppercase());
            out.extend(chars);
        }
    }
    out
}

/// How a typed child accessor reaches its value.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum AccKind {
    /// First child castable to the type — `Option<T>`.
    Child,
    /// All children castable to the type — `AstChildren<T>`.
    Children,
    /// Nth same-type child (positional disambiguation) — `Option<T>`.
    Nth(usize),
}

/// A planned typed child accessor for a struct node.
#[derive(Clone)]
pub(super) struct Accessor {
    pub(super) method: String,
    pub(super) ty: String,
    pub(super) kind: AccKind,
}

/// Plan the typed child accessors for a struct node from its ungram rule body.
///
/// Returns one [`Accessor`] per distinct method, with positional `nth`
/// disambiguation for same-type labeled fields and comma-list collapse.
pub(super) fn plan_accessors(grammar: &Grammar, rule: &Rule) -> Vec<Accessor> {
    use std::collections::BTreeMap;

    let fields = lower_rule(grammar, rule, None, false, false);
    if fields.is_empty() {
        return Vec::new();
    }

    let mut total: BTreeMap<&str, usize> = BTreeMap::new();
    let mut label_count: BTreeMap<&str, usize> = BTreeMap::new();
    let mut label_many: BTreeMap<&str, bool> = BTreeMap::new();
    for f in &fields {
        *total.entry(f.ty.as_str()).or_default() += 1;
        if let Some(l) = &f.label {
            *label_count.entry(l.as_str()).or_default() += 1;
            *label_many.entry(l.as_str()).or_default() |= f.many;
        }
    }

    // (accessor, came_from_label) — the flag drives same-type list suppression
    // in the post-pass below.
    let mut planned: Vec<(Accessor, bool)> = Vec::new();
    let mut emitted_unlabeled: BTreeSet<&str> = BTreeSet::new();
    let mut emitted_labels: BTreeSet<&str> = BTreeSet::new();
    let mut emitted_methods: BTreeSet<String> = BTreeSet::new();
    let mut running: BTreeMap<&str, usize> = BTreeMap::new();
    // Per type: are all same-type slots seen so far fixed singletons? Once an
    // optional/repeated same-type slot appears, every later `nth` is unreliable.
    let mut fixed_prefix: BTreeMap<&str, bool> = BTreeMap::new();
    for f in &fields {
        let idx = {
            let e = running.entry(f.ty.as_str()).or_default();
            let i = *e;
            *e += 1;
            i
        };
        let prior_fixed = *fixed_prefix.get(f.ty.as_str()).unwrap_or(&true);
        let this_fixed = !f.optional && !f.many;
        fixed_prefix
            .entry(f.ty.as_str())
            .and_modify(|b| *b &= this_fixed)
            .or_insert(this_fixed);
        let count = total[f.ty.as_str()];

        let (method, kind) = match &f.label {
            Some(label) => {
                if !emitted_labels.insert(label.as_str()) {
                    continue;
                }
                // A label appearing more than once, or on a `*`, is a list.
                let is_list = label_count[label.as_str()] > 1 || label_many[label.as_str()];
                if is_list {
                    (
                        sanitize_method(&pluralize(strip_lang_prefix(label))),
                        AccKind::Children,
                    )
                } else if count > 1 {
                    // Same type, distinct labels (lhs/rhs) — disambiguate by
                    // position, but only when the index is reliable at runtime:
                    //  - every earlier same-type slot must be a fixed singleton
                    //    (an optional/repeated one would shift this index), and
                    //  - if THIS slot is itself optional it must be the last of
                    //    its type, else when absent `nth(idx)` returns the next
                    //    same-type child and mislabels it.
                    let last_of_type = idx + 1 == count;
                    if !prior_fixed || (f.optional && !last_of_type) {
                        continue;
                    }
                    (sanitize_method(strip_lang_prefix(label)), AccKind::Nth(idx))
                } else {
                    (sanitize_method(strip_lang_prefix(label)), AccKind::Child)
                }
            }
            None => {
                if !emitted_unlabeled.insert(f.ty.as_str()) {
                    continue;
                }
                let snake = strip_lang_prefix(&to_snake(&f.ty)).to_string();
                if f.many || count > 1 {
                    (sanitize_method(&pluralize(&snake)), AccKind::Children)
                } else {
                    (sanitize_method(&snake), AccKind::Child)
                }
            }
        };

        if !emitted_methods.insert(method.clone()) {
            continue; // backstop: never emit a duplicate method name
        }
        planned.push((
            Accessor {
                method,
                ty: f.ty.clone(),
                kind,
            },
            f.label.is_some(),
        ));
    }

    // Suppress an auto-derived (unlabeled) `children::<T>()` list when T is already
    // named by an emitted labeled positional accessor (e.g. `receiver:KtExpr` in an
    // index expression): the list would also yield the named element, which is
    // misleading. Explicitly-labeled lists and uniform lists (no positional label)
    // are kept.
    let claimed: BTreeSet<String> = planned
        .iter()
        .filter(|(a, from_label)| *from_label && matches!(a.kind, AccKind::Child | AccKind::Nth(_)))
        .map(|(a, _)| a.ty.clone())
        .collect();
    planned
        .into_iter()
        .filter(|(a, from_label)| {
            !(!from_label && a.kind == AccKind::Children && claimed.contains(&a.ty))
        })
        .map(|(a, _)| a)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── String helpers ───────────────────────────────────────────────────

    #[test]
    fn pluralize_regular_and_irregular() {
        assert_eq!(pluralize("item"), "items");
        assert_eq!(pluralize("expr"), "exprs");
        // consonant + y -> ies (regression: was `entrys`).
        assert_eq!(pluralize("entry"), "entries");
        assert_eq!(pluralize("when_entry"), "when_entries");
        // vowel + y keeps y.
        assert_eq!(pluralize("key"), "keys");
        // sibilants take -es.
        assert_eq!(pluralize("class"), "classes");
        assert_eq!(pluralize("box"), "boxes");
        assert_eq!(pluralize("branch"), "branches");
        assert_eq!(pluralize("dish"), "dishes");
    }

    #[test]
    fn to_snake_and_pascal_round_trip() {
        assert_eq!(to_snake("ClassDecl"), "class_decl");
        assert_eq!(to_snake("KtWhenExpr"), "kt_when_expr");
        assert_eq!(pascal("class_decl"), "ClassDecl");
        assert_eq!(pascal("kt_when_expr"), "KtWhenExpr");
    }

    #[test]
    fn sanitize_method_renames_keywords() {
        assert_eq!(sanitize_method("type"), "type_");
        assert_eq!(sanitize_method("loop"), "loop_");
        assert_eq!(sanitize_method("body"), "body");
    }

    #[test]
    fn strip_lang_prefix_only_strips_kt() {
        assert_eq!(strip_lang_prefix("kt_name"), "name");
        assert_eq!(strip_lang_prefix("name"), "name");
        assert_eq!(strip_lang_prefix("kotlin"), "kotlin");
    }

    #[test]
    fn token_method_drops_kw_and_kt() {
        assert_eq!(token_method("CLASS_KW"), "class_token");
        assert_eq!(token_method("KT_VAL_KW"), "val_token");
        assert_eq!(token_method("STAR"), "star_token");
        assert_eq!(token_method("IDENT"), "ident_token");
    }

    // ── Accessor planning over real ungram fragments ──────────────────────

    fn plan(src: &str, node: &str) -> Vec<Accessor> {
        let grammar: Grammar = src.parse().expect("valid ungram");
        let n = grammar
            .iter()
            .find(|&n| grammar[n].name == node)
            .expect("node present");
        plan_accessors(&grammar, &grammar[n].rule)
    }

    fn method_kind<'a>(accs: &'a [Accessor], method: &str) -> Option<&'a AccKind> {
        accs.iter().find(|a| a.method == method).map(|a| &a.kind)
    }

    #[test]
    fn fixed_same_type_pair_gets_positional_nth() {
        // lhs/rhs are both fixed singletons -> reliable nth(0)/nth(1).
        let accs = plan("Expr = 'x'\nBin = lhs:Expr '+' rhs:Expr\n", "Bin");
        assert_eq!(method_kind(&accs, "lhs"), Some(&AccKind::Nth(0)));
        assert_eq!(method_kind(&accs, "rhs"), Some(&AccKind::Nth(1)));
    }

    #[test]
    fn trailing_optional_same_type_is_reliable() {
        // `then` fixed, `else` optional but last -> both nth reliable.
        let accs = plan(
            "Stmt = 'x'\nExpr = 'y'\nIf = 'if' cond:Expr then:Stmt ('else' alt:Stmt)?\n",
            "If",
        );
        assert_eq!(method_kind(&accs, "cond"), Some(&AccKind::Child));
        assert_eq!(method_kind(&accs, "then"), Some(&AccKind::Nth(0)));
        assert_eq!(method_kind(&accs, "alt"), Some(&AccKind::Nth(1)));
    }

    #[test]
    fn variable_length_prefix_suppresses_nth() {
        // A leading optional/repeated same-type slot makes a later labeled slot's
        // index unreliable, so no broken positional accessor is emitted (C3).
        let accs = plan(
            "Expr = 'e'\nLocal = 'l'\nFor = 'for' '(' (Local | Expr (',' Expr)*)? ';' cond:Expr? ';' (Expr (',' Expr)*)? ')' body:Stmt\nStmt = 'x'\n",
            "For",
        );
        assert!(
            method_kind(&accs, "cond").is_none(),
            "condition index is not statically knowable"
        );
        // The collective exprs are still reachable as a list.
        assert!(matches!(
            method_kind(&accs, "exprs"),
            Some(AccKind::Children)
        ));
        // The non-Expr init alternative still gets its own accessor (C2).
        assert!(matches!(method_kind(&accs, "local"), Some(AccKind::Child)));
    }

    #[test]
    fn labeled_positional_suppresses_same_type_list() {
        // `receiver:E E*`: the receiver is a named positional element, so the bulk
        // `children::<E>()` list (which would also include the receiver) is
        // suppressed — only `receiver()` is emitted.
        let accs = plan("E = 'e'\nIdx = receiver:E E*\n", "Idx");
        assert!(method_kind(&accs, "receiver").is_some());
        assert!(
            method_kind(&accs, "es").is_none() && method_kind(&accs, "exprs").is_none(),
            "no overlapping list accessor for the claimed type"
        );
    }

    #[test]
    fn uniform_list_without_label_keeps_its_accessor() {
        // No positional label -> the repeated type is a clean list.
        let accs = plan("E = 'e'\nPath = E E*\n", "Path");
        assert!(matches!(method_kind(&accs, "es"), Some(AccKind::Children)));
    }

    #[test]
    fn inline_alternation_exposes_each_branch_type() {
        // `NameRef '=' Expr | Expr`: Expr appears in both branches but is ONE slot
        // (max across branches), and NameRef stays optional — both reachable (C2).
        let accs = plan(
            "Expr = 'e'\nNameRef = 'n'\nElem = NameRef '=' Expr | Expr\n",
            "Elem",
        );
        assert_eq!(method_kind(&accs, "expr"), Some(&AccKind::Child));
        assert_eq!(method_kind(&accs, "name_ref"), Some(&AccKind::Child));
    }
}
