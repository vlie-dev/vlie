// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Generated Kotlin files, each written from a model of its declarations that
//! says what the collector must find, and the ids of what it finds.

use proptest::collection::vec;
use proptest::option::of;
use proptest::prelude::*;
use proptest::sample::select;
use vlie_core::Language;
use vlie_item_tree::decl_syntax::{
    annotation_nodes, default_value_nodes, kotlin_body, parameter_nodes,
};
use vlie_item_tree::{
    ClassItem, FileAstId, Item, MemberItem, Name, PropertyItem, declaration_node, declaration_nodes,
};
use vlie_parse_queries::{ParseMode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

use super::{MODES, items, parse, script, tree};

/// An id with the kinds of node it can name and the name that node writes.
type Named = (FileAstId, &'static [SyntaxKind], Option<Name>);

fn name_property(property: &PropertyItem, out: &mut Vec<Named>) {
    const KINDS: &[SyntaxKind] = &[SyntaxKind::KT_PROPERTY_DECL, SyntaxKind::KT_CLASS_PARAM];
    out.push((property.ast_id, KINDS, Some(property.name.clone())));
    for accessor in &property.accessors {
        let kind: &[SyntaxKind] = if accessor.setter {
            &[SyntaxKind::KT_SETTER]
        } else {
            &[SyntaxKind::KT_GETTER]
        };
        out.push((accessor.ast_id, kind, None));
    }
}

fn name_class(class: &ClassItem, out: &mut Vec<Named>) {
    const KINDS: &[SyntaxKind] = &[SyntaxKind::KT_CLASS_DECL, SyntaxKind::KT_OBJECT_DECL];
    out.push((class.ast_id, KINDS, class.name.clone()));
    name_members(&class.members, out);
}

fn name_members(members: &[MemberItem], out: &mut Vec<Named>) {
    for member in members.iter().filter(|member| !member.is_generated()) {
        match member {
            MemberItem::Method(f) => {
                out.push((f.ast_id, &[SyntaxKind::KT_FUN_DECL], Some(f.name.clone())));
            }
            MemberItem::Property(p) => name_property(p, out),
            MemberItem::Constructor(c) => {
                const KINDS: &[SyntaxKind] = &[
                    SyntaxKind::KT_PRIMARY_CONSTRUCTOR,
                    SyntaxKind::KT_SECONDARY_CONSTRUCTOR,
                ];
                out.push((c.ast_id, KINDS, None));
            }
            MemberItem::EnumConstant(c) => {
                out.push((c.ast_id, &[SyntaxKind::KT_ENUM_ENTRY], Some(c.name.clone())));
                name_members(&c.body_members, out);
            }
            MemberItem::Initializer(i) => out.push((i.ast_id, &[SyntaxKind::KT_INIT_BLOCK], None)),
            MemberItem::Nested(class) => name_class(class, out),
            MemberItem::TypeAlias(a) => {
                let kind = &[SyntaxKind::KT_TYPEALIAS_DECL];
                out.push((a.ast_id, kind, Some(a.name.clone())));
            }
            MemberItem::Field(f) => panic!("Kotlin source declares no field: {f:?}"),
        }
    }
}

/// The name the declaration `node` writes.
fn written_name(node: &SyntaxNode) -> Option<String> {
    let name = node
        .children()
        .find(|child| child.kind() == SyntaxKind::KT_NAME)?;
    Some(name.text().to_string().trim().trim_matches('`').to_owned())
}

/// Where the annotations, the parameters with their defaults and the body of
/// each declaration of `text` stand.
fn syntax_ranges(text: &str, mode: ParseMode) -> Vec<impl PartialEq + std::fmt::Debug> {
    let language = Language::Kotlin;
    let ranges =
        |nodes: Vec<SyntaxNode>| -> Vec<_> { nodes.iter().map(SyntaxNode::text_range).collect() };
    declaration_nodes(&parse(text, mode), language)
        .iter()
        .map(|node| {
            let parameters = parameter_nodes(node, language);
            let defaults: Vec<_> = parameters
                .iter()
                .map(|parameter| ranges(default_value_nodes(parameter, language)))
                .collect();
            (
                ranges(annotation_nodes(node, language)),
                ranges(parameters),
                defaults,
                (node.kind() == SyntaxKind::KT_FUN_DECL).then(|| kotlin_body(node)),
            )
        })
        .collect()
}

/// Check that each declaration of `text` has an id of its own, which leads
/// back to the node that declares it in both parses.
pub(super) fn ids_name_their_nodes(text: &str) {
    let tree = tree(text);
    let mut named = Vec::new();
    for item in &tree.items {
        match item {
            Item::Class(class) => name_class(class, &mut named),
            Item::Function(f) => {
                named.push((f.ast_id, &[SyntaxKind::KT_FUN_DECL], Some(f.name.clone())));
            }
            Item::Property(p) => name_property(p, &mut named),
            Item::TypeAlias(a) => {
                let kind = &[SyntaxKind::KT_TYPEALIAS_DECL];
                named.push((a.ast_id, kind, Some(a.name.clone())));
            }
            Item::Module(module) => panic!("Kotlin source declares no module: {module:?}"),
        }
    }
    for mode in MODES {
        let root = parse(text, mode);
        let nodes = declaration_nodes(&root, Language::Kotlin);
        let mut ids: Vec<_> = named.iter().map(|(id, ..)| id.0 as usize).collect();
        ids.sort_unstable();
        let all: Vec<_> = (0..nodes.len()).collect();
        assert_eq!(ids, all, "one id for each node of {text:?}");
        for (id, kinds, name) in &named {
            let node = &nodes[id.0 as usize];
            assert!(
                kinds.contains(&node.kind()),
                "{:?} in {text:?}",
                node.kind()
            );
            assert_eq!(
                declaration_node(&root, *id, Language::Kotlin).as_ref(),
                Some(node)
            );
            if let (Some(name), Some(written)) = (name, written_name(node)) {
                assert_eq!(name.as_str(), written, "{text:?}");
            }
        }
    }
    let [full, diet] = MODES.map(|mode| syntax_ranges(text, mode));
    assert_eq!(full, diet, "the parse modes disagree for {text:?}");
}

#[test]
fn ids_lead_back_through_every_kind_of_declaration() {
    ids_name_their_nodes(
        "@file:A\npackage p\nimport a.B\n\
         class C<T>(val a: Int, b: Int, private var `c d`: T) : D by e {\n\
         init { class Local }\n constructor() : this(1, 2, x)\n\
         var f: Int = object : I { val inner = 1 }.inner\n get() = field\n private set\n\
         enum class G(val h: Int) { J(1) { fun k() {} val l = 1 }, M(2); fun n() {} }\n\
         companion object { const val o = 1 }\n typealias Q = Int }\n\
         data class R(val s: Int)\nval t by lazy { fun u() {} }\nfun v() = w { fun x() {} }",
    );
}

/// A declaration, with what its source is and what the collector must find.
#[derive(Clone, Debug)]
struct Written {
    source: String,
    found: String,
}

fn name() -> impl Strategy<Value = &'static str> {
    // Soft keywords and quoted names are names like any other.
    select(vec![
        "a", "B", "value", "data", "open", "`is`", "`x y`", "é", "名", "_z", "field",
    ])
}

fn plain(name: &str) -> &str {
    name.trim_matches('`')
}

fn type_text() -> impl Strategy<Value = String> {
    let leaf = select(vec!["Int", "a.b.C", "`in`.D", "T?"]).prop_map(str::to_owned);
    leaf.prop_recursive(3, 8, 2, |inner| {
        prop_oneof![
            inner.clone().prop_map(|ty| format!("List<{ty}>")),
            (inner.clone(), inner.clone()).prop_map(|(a, b)| format!("M<out {a}, in {b}>")),
            (inner.clone(), inner.clone()).prop_map(|(a, b)| format!("({a}) -> {b}")),
            inner.prop_map(|ty| format!("suspend () -> {ty}")),
        ]
    })
}

/// An expression whose text has what can mislead a scan for its end.
fn expression() -> impl Strategy<Value = &'static str> {
    select(vec![
        "1",
        "\"}\"",
        "\"${ run { \"{\" } }\"",
        "\"\"\"\n fun no() {} \" {\"\"\"",
        "'{'",
        "g(1, { x -> x }) { 2 }",
        "object : I { val no = 1; fun no() {} }",
        "if (c) { 1 } else { 2 }",
        "when (x) { 1 -> { } else -> 2 }",
        "{ val no = 1 }",
        "try { 1 } catch (e: E) { 2 } finally { }",
        "listOf(1, /* ) } */ 2)[0]",
    ])
}

fn trivia() -> impl Strategy<Value = &'static str> {
    select(vec![" ", "\n", " /* } */ ", " // {\n", "\n\n  "])
}

fn parameters() -> impl Strategy<Value = Written> {
    vec((name(), type_text(), of(expression())), 0..3).prop_map(|parameters| {
        let source: Vec<_> = parameters
            .iter()
            .map(|(name, ty, default)| match default {
                Some(value) => format!("{name}: {ty} = {value}"),
                None => format!("{name}: {ty}"),
            })
            .collect();
        let found: Vec<_> = parameters
            .iter()
            .map(|(name, ty, default)| {
                let default = if default.is_some() { " = ..." } else { "" };
                format!("{}: {}{default}", plain(name), ty.replace('`', ""))
            })
            .collect();
        Written {
            source: source.join(", "),
            found: found.join(", "),
        }
    })
}

fn a_function() -> impl Strategy<Value = Written> {
    (
        name(),
        parameters(),
        of(type_text()),
        expression(),
        0..3,
        trivia(),
    )
        .prop_map(|(name, parameters, result, value, body, gap)| {
            let written = result
                .as_ref()
                .map(|ty| format!(": {ty}"))
                .unwrap_or_default();
            let body = match body {
                0 => format!("{gap}= {value}"),
                1 => format!("{gap}{{ val no = {value}\n class No }}"),
                _ => String::new(),
            };
            Written {
                source: format!("fun {name}({}){written}{body}", parameters.source),
                found: format!(
                    "fun {}({}){}",
                    plain(name),
                    parameters.found,
                    written.replace('`', "")
                ),
            }
        })
}

fn a_property() -> impl Strategy<Value = Written> {
    (any::<bool>(), name(), of(type_text()), expression(), 0..4).prop_map(
        |(is_var, name, ty, value, form)| {
            let keyword = if is_var { "var" } else { "val" };
            let written = ty.map(|ty| format!(": {ty}")).unwrap_or_default();
            let rest = match form {
                0 => format!(" = {value}"),
                1 => format!(" by {value}"),
                2 => format!("\n get() = {value}"),
                _ => format!(" = {value}\n get() {{ return {value} }}"),
            };
            Written {
                source: format!("{keyword} {name}{written}{rest}"),
                found: format!("{keyword} {}{}", plain(name), written.replace('`', "")),
            }
        },
    )
}

/// The declarations `members` with `gap` after each, on lines of their own.
fn join(members: &[Written], gap: &str) -> Written {
    let source: Vec<_> = members
        .iter()
        .map(|m| format!("{}{gap}", m.source))
        .collect();
    let found: Vec<_> = members.iter().map(|m| m.found.as_str()).collect();
    Written {
        source: source.join("\n"),
        found: found.join("; "),
    }
}

fn a_declaration() -> impl Strategy<Value = Written> {
    let leaf = prop_oneof![
        a_function(),
        a_property(),
        (name(), type_text()).prop_map(|(name, ty)| Written {
            source: format!("typealias {name} = {ty}"),
            found: format!("typealias {} = {}", plain(name), ty.replace('`', "")),
        }),
    ];
    leaf.prop_recursive(3, 24, 4, |inner| {
        let members = || vec(inner.clone(), 0..4);
        prop_oneof![
            (name(), members(), trivia()).prop_map(|(name, members, gap)| {
                let body = join(&members, gap);
                Written {
                    source: format!("object {name}{gap}{{{}}}", body.source),
                    found: format!("Object {} {{{}}}", plain(name), body.found),
                }
            }),
            (name(), members(), expression(), trivia()).prop_map(|(name, members, value, gap)| {
                let body = join(&members, gap);
                let separator = if members.is_empty() { "" } else { "; " };
                Written {
                    source: format!(
                        "class {name}{gap}{{ init {{ val no = {value} }}\n{}}}",
                        body.source
                    ),
                    found: format!("Class {} {{init{separator}{}}}", plain(name), body.found),
                }
            }),
            (name(), parameters(), members(), trivia()).prop_map(
                |(name, parameters, members, gap)| {
                    let body = join(&members, gap);
                    let separator = if members.is_empty() { "" } else { "; " };
                    Written {
                        source: format!(
                            "class {name}({}) : Base<A>(\"{{\"), I by d {{{}}}",
                            parameters.source, body.source
                        ),
                        found: format!(
                            "Class {} {{constructor({}){separator}{}}}",
                            plain(name),
                            parameters.found,
                            body.found
                        ),
                    }
                }
            ),
        ]
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn the_collector_finds_what_a_file_declares(
        declarations in vec(a_declaration(), 0..5),
        gap in trivia(),
    ) {
        let file = join(&declarations, gap);
        prop_assert_eq!(&items(&tree(&file.source)), &file.found, "{}", file.source);
        prop_assert_eq!(&items(&script(&file.source)), &file.found, "{}", file.source);
        ids_name_their_nodes(&file.source);
    }

    /// A declaration cut off anywhere still gives each id one node, and the
    /// whole ones before it stay as they were.
    #[test]
    fn a_file_cut_short_keeps_what_comes_before(
        first in a_function(),
        last in a_declaration(),
        cut in any::<prop::sample::Index>(),
    ) {
        let whole = tree(&first.source);
        let ends: Vec<_> = last.source.char_indices().map(|(at, _)| at).collect();
        let source = format!("{}\n\n{}", first.source, &last.source[..ends[cut.index(ends.len())]]);
        for mode in MODES {
            let root = parse(&source, mode);
            let found = vlie_item_tree::extract_item_tree(whole.file, &root, Language::Kotlin);
            prop_assert_eq!(found.items.first(), whole.items.first(), "{}", source);
        }
    }
}
