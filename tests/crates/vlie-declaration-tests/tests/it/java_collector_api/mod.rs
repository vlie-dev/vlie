// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the item tree collector reads from Java declarations. Each item is
//! rendered as one line, so a table states what the language says it declares.

mod attr;
mod class;
mod constants;
mod decl_syntax;
mod entry;
mod import_spans;
mod imports;
mod malformed;
mod members;
mod module;
mod permits;
mod types;

use vlie_core::{FileId, Language};
use vlie_item_tree::{
    Annotation, ClassItem, ClassKind, FunctionItem, Item, ItemTree, MemberItem, Modifiers,
    ParamItem, TypeParam, TypeRef, Visibility, WildcardBound, extract_item_tree,
};
use vlie_parse_queries::{AstNode, ParseMode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

fn root(text: &str) -> SyntaxNode {
    vlie_parse_queries::parse_java(text, ParseMode::Diet)
        .tree()
        .syntax()
        .clone()
}

fn full_root(text: &str) -> SyntaxNode {
    vlie_parse_queries::parse_java(text, ParseMode::Full)
        .tree()
        .syntax()
        .clone()
}

fn tree_of(root: &SyntaxNode) -> ItemTree {
    extract_item_tree(FileId::new(0), root, Language::Java)
}

fn tree(text: &str) -> ItemTree {
    tree_of(&root(text))
}

/// The first node of `kind`, in source order.
fn node(root: &SyntaxNode, kind: SyntaxKind) -> SyntaxNode {
    root.descendants()
        .find(|n| n.kind() == kind)
        .unwrap_or_else(|| panic!("a {kind:?} in {:?}", root.text()))
}

fn top_classes(tree: &ItemTree) -> Vec<&ClassItem> {
    tree.items
        .iter()
        .filter_map(|item| match item {
            Item::Class(class) => Some(&**class),
            _ => None,
        })
        .collect()
}

/// The one top-level class `text` declares.
fn class(text: &str) -> ClassItem {
    let tree = tree(text);
    match top_classes(&tree)[..] {
        [class] => class.clone(),
        ref classes => panic!("one class in {text:?}: {classes:?}"),
    }
}

/// The type of the field `C` declares by `written`.
fn field_type(written: &str) -> TypeRef {
    let text = format!("class C {{ {written} f; }}");
    match &class(&text).members[..] {
        [MemberItem::Field(field)] => field.type_ref.clone(),
        members => panic!("one field in {text:?}: {members:?}"),
    }
}

fn words(modifiers: Modifiers) -> Vec<&'static str> {
    [
        (Modifiers::ABSTRACT, "abstract"),
        (Modifiers::STATIC, "static"),
        (Modifiers::FINAL, "final"),
        (Modifiers::DEFAULT, "default"),
        (Modifiers::SEALED, "sealed"),
        (Modifiers::NON_SEALED, "non-sealed"),
        (Modifiers::NATIVE, "native"),
        (Modifiers::SYNCHRONIZED, "synchronized"),
        (Modifiers::TRANSIENT, "transient"),
        (Modifiers::VOLATILE, "volatile"),
        (Modifiers::STRICTFP, "strictfp"),
        (Modifiers::TRANSITIVE, "transitive"),
        (Modifiers::VARARG, "vararg"),
        (Modifiers::DEPRECATED_BY_DOC, "deprecated"),
    ]
    .into_iter()
    .filter(|(flag, _)| modifiers.contains(*flag))
    .map(|(_, word)| word)
    .collect()
}

fn access(visibility: Visibility) -> &'static str {
    match visibility {
        Visibility::Public => "public",
        Visibility::Protected => "protected",
        Visibility::Private => "private",
        Visibility::PackagePrivate => "",
        other => panic!("no Java access {other:?}"),
    }
}

/// `parts` with one space between the ones that aren't empty.
fn spaced<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    parts
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn annotated_by(annotations: &[Annotation]) -> String {
    annotations
        .iter()
        .map(|a| {
            let qualifier = a.qualifier.iter().flat_map(|q| q.iter());
            let path: Vec<&str> = qualifier.chain([&a.name]).map(|n| n.as_str()).collect();
            format!("@{}", path.join("."))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn list(types: &[TypeRef]) -> String {
    types.iter().map(ty).collect::<Vec<_>>().join(", ")
}

/// A type as `a.Outer<X>.Inner<Y>`, an array as `[Element]`, an annotation
/// before what it stands on, with `^1` for the class one outward of the type,
/// and a type that can't be read as `!`.
fn ty(type_ref: &TypeRef) -> String {
    match type_ref {
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            qualifier_args,
            ..
        } => {
            let segment = |name: &str, args: &[TypeRef]| match args {
                [] => name.to_owned(),
                args => format!("{name}<{}>", list(args)),
            };
            let outer = qualifier.iter().enumerate().map(|(i, name)| {
                segment(
                    name.as_str(),
                    qualifier_args.get(i).map_or(&[][..], |args| args),
                )
            });
            outer
                .chain([segment(name.as_str(), type_args)])
                .collect::<Vec<_>>()
                .join(".")
        }
        TypeRef::Array { element, .. } => format!("[{}]", ty(element)),
        TypeRef::Primitive(primitive) => format!("{primitive:?}").to_lowercase(),
        TypeRef::Wildcard { bound: None } => "?".to_owned(),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, bound)),
        } => format!("? extends {}", ty(bound)),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Super, bound)),
        } => format!("? super {}", ty(bound)),
        TypeRef::Annotated {
            annotations,
            outward,
            inner,
        } => {
            let on = match outward {
                0 => String::new(),
                outward => format!("^{outward}"),
            };
            format!("{}{on} {}", annotated_by(annotations), ty(inner))
        }
        TypeRef::Intersection(bounds) => bounds.iter().map(ty).collect::<Vec<_>>().join(" & "),
        TypeRef::Error => "!".to_owned(),
        other => panic!("no Java type {other:?}"),
    }
}

fn type_params(params: &[TypeParam]) -> String {
    if params.is_empty() {
        return String::new();
    }
    let params: Vec<String> = params
        .iter()
        .map(|p| {
            let bounds = list(&p.bounds);
            let bounds = match &bounds[..] {
                "" => String::new(),
                bounds => format!("extends {bounds}"),
            };
            spaced([&annotated_by(&p.annotations)[..], p.name.as_str(), &bounds])
        })
        .collect();
    format!("<{}>", params.join(", "))
}

fn param(param: &ParamItem) -> String {
    spaced(
        [&annotated_by(&param.annotations)[..]]
            .into_iter()
            .chain(words(param.modifiers))
            .chain([&ty(&param.type_ref)[..], param.name.as_str()]),
    )
}

fn params(params: &[ParamItem]) -> String {
    format!(
        "({})",
        params.iter().map(param).collect::<Vec<_>>().join(", ")
    )
}

fn throws(types: &[TypeRef]) -> String {
    match types {
        [] => String::new(),
        types => format!("throws {}", list(types)),
    }
}

fn header(annotations: &[Annotation], visibility: Visibility, modifiers: Modifiers) -> String {
    spaced(
        [&annotated_by(annotations)[..], access(visibility)]
            .into_iter()
            .chain(words(modifiers)),
    )
}

fn method(m: &FunctionItem) -> String {
    let returned = m.return_type.as_ref().map_or("void".to_owned(), ty);
    spaced([
        &header(&m.annotations, m.visibility, m.modifiers)[..],
        &type_params(&m.type_params),
        &returned,
        &format!("{}{}", m.name.as_str(), params(&m.params)),
        &throws(&m.throws),
        if m.has_default_value { "= value" } else { "" },
        if m.has_body { "{}" } else { "" },
    ])
}

/// A class's header, its members left out.
fn class_line(c: &ClassItem) -> String {
    let clause = |word: &str, types: &[TypeRef]| match types {
        [] => String::new(),
        types => format!("{word} {}", list(types)),
    };
    let kind = match c.kind {
        ClassKind::Class => "class",
        ClassKind::Interface => "interface",
        ClassKind::Enum => "enum",
        ClassKind::Record => "record",
        ClassKind::AnnotationDecl => "@interface",
        other => panic!("no Java class {other:?}"),
    };
    let components = match c.kind {
        ClassKind::Record => params(&c.record_components),
        _ => String::new(),
    };
    let named = format!(
        "{}{}{components}",
        c.name.as_ref().map_or("_", |n| n.as_str()),
        type_params(&c.type_params)
    );
    spaced([
        &header(&c.annotations, c.visibility, c.modifiers)[..],
        kind,
        &named,
        &clause("extends", c.superclass.as_slice()),
        &clause("implements", &c.interfaces),
        &clause("permits", &c.permits),
    ])
}

fn member(item: &MemberItem) -> String {
    match item {
        MemberItem::Method(m) => method(m),
        MemberItem::Field(f) => spaced([
            &header(&f.annotations, f.visibility, f.modifiers)[..],
            &ty(&f.type_ref),
            f.name.as_str(),
            if f.has_initializer { "=" } else { "" },
        ]),
        MemberItem::Constructor(c) => spaced([
            &header(&c.annotations, c.visibility, c.modifiers)[..],
            &type_params(&c.type_params),
            &format!("new{}", params(&c.params)),
            &throws(&c.throws),
        ]),
        MemberItem::EnumConstant(c) => {
            assert!(
                c.has_body || c.body_members.is_empty(),
                "only a body holds members: {c:?}"
            );
            let body = match c.has_body {
                true => format!("{{ {} }}", lines(&c.body_members).join("; ")),
                false => String::new(),
            };
            let deprecated = if c.deprecated_by_doc {
                "deprecated"
            } else {
                ""
            };
            spaced([
                &annotated_by(&c.annotations)[..],
                deprecated,
                c.name.as_str(),
                &body,
            ])
        }
        MemberItem::Initializer(i) => if i.is_static { "static {}" } else { "{}" }.to_owned(),
        MemberItem::Nested(c) => class_line(c),
        other => panic!("no Java member {other:?}"),
    }
}

fn lines(members: &[MemberItem]) -> Vec<String> {
    members.iter().map(member).collect()
}

/// Checks the members the one class of each text declares.
#[track_caller]
fn check_members(cases: &[(&str, &[&str])]) {
    for (text, expected) in cases {
        assert_eq!(lines(&class(text).members), *expected, "{text}");
    }
}

/// Checks the header of the one class of each text.
#[track_caller]
fn check_headers(cases: &[(&str, &str)]) {
    for (text, expected) in cases {
        assert_eq!(class_line(&class(text)), *expected, "{text}");
    }
}
