// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the item tree keeps of a Kotlin file, and the name and call rules the
//! rest of the workspace reads from it. Each source is read from a full parse
//! and from a diet one, which must give the same declarations.

mod annot;
mod constants;
mod decl;
mod decl_syntax;
mod expect_actual;
mod file_types;
mod generated;
mod import_spans;
mod jvm_names;
mod kotlin_args;
mod malformed;
mod modifiers;
mod properties;
mod synthetic;
mod types;

use vlie_core::{FileId, Language};
use vlie_item_tree::{
    Annotation, AnnotationArgument, ClassItem, ConstructorItem, FunctionItem, Item, ItemTree,
    MemberItem, ParamItem, PropertyItem, TypeParam, TypeRef, Variance, WildcardBound,
    extract_item_tree,
};
use vlie_parse_queries::{AstNode, ParseMode, SyntaxNode, parse_kotlin, parse_kotlin_script};
use vlie_type_model::Nullability;

const MODES: [ParseMode; 2] = [ParseMode::Full, ParseMode::Diet];

fn parse(text: &str, mode: ParseMode) -> SyntaxNode {
    parse_kotlin(text, mode).tree().syntax().clone()
}

/// The item tree of `text`, the same one from both parses.
fn tree(text: &str) -> ItemTree {
    let [full, diet] =
        MODES.map(|mode| extract_item_tree(FileId::new(0), &parse(text, mode), Language::Kotlin));
    assert_eq!(full, diet, "the parse modes disagree for {text:?}");
    full
}

/// The item tree of the script `text`, the same one from both parses.
fn script(text: &str) -> ItemTree {
    let [full, diet] = MODES.map(|mode| {
        let root = parse_kotlin_script(text, mode).tree().syntax().clone();
        extract_item_tree(FileId::new(0), &root, Language::KotlinScript)
    });
    assert_eq!(full, diet, "the parse modes disagree for {text:?}");
    full
}

/// The first class or object of `text`.
fn class(text: &str) -> ClassItem {
    tree(text)
        .items
        .iter()
        .find_map(|item| match item {
            Item::Class(class) => Some(class.as_ref().clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no class in {text:?}"))
}

/// The first top-level function of `text`.
fn function(text: &str) -> FunctionItem {
    tree(text)
        .items
        .iter()
        .find_map(|item| match item {
            Item::Function(function) => Some(function.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no function in {text:?}"))
}

/// The first top-level property of `text`.
fn property(text: &str) -> PropertyItem {
    tree(text)
        .items
        .iter()
        .find_map(|item| match item {
            Item::Property(property) => Some(property.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no property in {text:?}"))
}

fn constructors(class: &ClassItem) -> Vec<&ConstructorItem> {
    class
        .members
        .iter()
        .filter_map(|member| match member {
            MemberItem::Constructor(constructor) => Some(constructor),
            _ => None,
        })
        .collect()
}

/// The method `name` of `class`.
fn method<'a>(class: &'a ClassItem, name: &str) -> &'a FunctionItem {
    class
        .members
        .iter()
        .find_map(|member| match member {
            MemberItem::Method(method) if method.name.as_str() == name => Some(method),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no method {name}"))
}

/// `items` as `show` writes each, with commas between them.
fn list<T>(items: &[T], show: impl Fn(&T) -> String) -> String {
    items.iter().map(show).collect::<Vec<_>>().join(", ")
}

fn nullable(text: String, nullability: Nullability) -> String {
    match nullability {
        Nullability::Nullable => format!("{text}?"),
        Nullability::NotNull => text,
        Nullability::Unknown => format!("{text}!"),
    }
}

fn type_args(args: &[TypeRef]) -> String {
    if args.is_empty() {
        String::new()
    } else {
        format!("<{}>", list(args, ty))
    }
}

/// `ty` as Kotlin writes it, with `<error>` for a type the source lacks.
fn ty(ty_ref: &TypeRef) -> String {
    match ty_ref {
        TypeRef::Named {
            qualifier,
            name,
            type_args: args,
            qualifier_args,
            nullable: nullability,
        } => {
            let mut text = String::new();
            for (index, segment) in qualifier.iter().enumerate() {
                let args = qualifier_args.get(index).map_or(&[][..], |args| args);
                text.push_str(&format!("{segment}{}.", type_args(args)));
            }
            text.push_str(&format!("{name}{}", type_args(args)));
            nullable(text, *nullability)
        }
        TypeRef::Function {
            context,
            receiver,
            params,
            ret,
            suspend,
            nullable: nullability,
        } => {
            let mut text = String::new();
            if *suspend {
                text.push_str("suspend ");
            }
            if !context.is_empty() {
                text.push_str(&format!("context({}) ", list(context, ty)));
            }
            if let Some(receiver) = receiver {
                text.push_str(&format!("{}.", ty(receiver)));
            }
            text.push_str(&format!("({}) -> {}", list(params, ty), ty(ret)));
            match nullability {
                Nullability::NotNull => text,
                other => nullable(format!("({text})"), *other),
            }
        }
        TypeRef::Wildcard { bound: None } => "*".to_owned(),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, bound)),
        } => format!("out {}", ty(bound)),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Super, bound)),
        } => format!("in {}", ty(bound)),
        TypeRef::DefinitelyNonNull(inner) => format!("({} & Any)", ty(inner)),
        TypeRef::Annotated {
            annotations, inner, ..
        } => format!("[{}] {}", annotations_text(annotations), ty(inner)),
        TypeRef::Error => "<error>".to_owned(),
        other => panic!("Kotlin source writes no {other:?}"),
    }
}

/// `annotation` as Kotlin writes it, with its use-site target.
fn annotation_text(annotation: &Annotation) -> String {
    let mut text = "@".to_owned();
    if let Some(target) = &annotation.use_site {
        text.push_str(&format!("{target}:"));
    }
    for segment in annotation.qualifier.iter().flatten() {
        text.push_str(&format!("{segment}."));
    }
    text.push_str(annotation.name.as_str());
    if !annotation.arguments.is_empty() {
        text.push_str(&format!("({})", list(&annotation.arguments, argument_text)));
    }
    text
}

fn annotations_text(annotations: &[Annotation]) -> String {
    annotations
        .iter()
        .map(annotation_text)
        .collect::<Vec<_>>()
        .join(" ")
}

/// What `argument` is known to be: `.X` for a constant, `a.B::class`, a
/// number, a Boolean, a quoted string, `[...]` or an annotation, and `?` for a
/// value the tree doesn't keep.
fn argument_text(argument: &AnnotationArgument) -> String {
    let mut known = Vec::new();
    if let Some(path) = &argument.class_literal {
        let path: Vec<_> = path.iter().map(|name| name.as_str()).collect();
        known.push(format!("{}::class", path.join(".")));
    }
    if let Some(name) = &argument.enum_constant {
        known.push(format!(".{name}"));
    }
    known.extend(argument.boolean.map(|value| value.to_string()));
    known.extend(argument.number.as_ref().map(|value| value.to_string()));
    known.extend(
        argument
            .string_value
            .as_ref()
            .map(|text| format!("{text:?}")),
    );
    if let Some(elements) = &argument.elements {
        known.push(format!("[{}]", list(elements, argument_text)));
    }
    if let Some(annotation) = &argument.annotation {
        known.push(annotation_text(annotation));
    }
    let value = if known.is_empty() {
        "?".to_owned()
    } else {
        known.join("|")
    };
    match &argument.name {
        Some(name) => format!("{name} = {value}"),
        None => value,
    }
}

fn type_param(param: &TypeParam) -> String {
    let mut text = String::new();
    if !param.annotations.is_empty() {
        text.push_str(&format!("[{}] ", annotations_text(&param.annotations)));
    }
    if param.is_reified {
        text.push_str("reified ");
    }
    text.push_str(match param.variance {
        Variance::Invariant => "",
        Variance::Covariant => "out ",
        Variance::Contravariant => "in ",
    });
    text.push_str(param.name.as_str());
    if !param.bounds.is_empty() {
        let bounds: Vec<_> = param.bounds.iter().map(ty).collect();
        text.push_str(&format!(" : {}", bounds.join(" & ")));
    }
    text
}

/// `name: Type` with ` = ...` for a parameter that has a default.
fn param(param: &ParamItem) -> String {
    let default = if param.has_default() { " = ..." } else { "" };
    format!("{}: {}{default}", param.name, ty(&param.type_ref))
}

/// The declarations of `members` in order, a class with its members in braces.
fn outline(members: &[MemberItem]) -> String {
    members.iter().map(member).collect::<Vec<_>>().join("; ")
}

fn member(member: &MemberItem) -> String {
    match member {
        MemberItem::Method(f) => signature(f),
        MemberItem::Property(p) => property_text(p),
        MemberItem::Constructor(c) => format!("constructor({})", list(&c.params, param)),
        MemberItem::EnumConstant(c) if c.has_body => {
            format!("{} {{{}}}", c.name, outline(&c.body_members))
        }
        MemberItem::EnumConstant(c) => c.name.to_string(),
        MemberItem::Initializer(_) => "init".to_owned(),
        MemberItem::Nested(c) => class_text(c),
        MemberItem::TypeAlias(a) => format!("typealias {} = {}", a.name, ty(&a.aliased_type)),
        MemberItem::Field(f) => panic!("Kotlin source declares no field: {f:?}"),
    }
}

fn class_text(class: &ClassItem) -> String {
    let name = class.name.as_ref().map_or("<none>", |name| name.as_str());
    format!("{:?} {name} {{{}}}", class.kind, outline(&class.members))
}

fn property_text(property: &PropertyItem) -> String {
    let keyword = if property.is_var { "var" } else { "val" };
    let written = property.type_ref.as_ref().map(|t| format!(": {}", ty(t)));
    format!("{keyword} {}{}", property.name, written.unwrap_or_default())
}

fn signature(function: &FunctionItem) -> String {
    let written = function.return_type.as_ref();
    format!(
        "fun {}({}){}",
        function.name,
        list(&function.params, param),
        written.map(|t| format!(": {}", ty(t))).unwrap_or_default()
    )
}

/// The items of `tree` in order, as [`outline`] writes members.
fn items(tree: &ItemTree) -> String {
    let text = |item: &Item| match item {
        Item::Class(class) => class_text(class),
        Item::Function(function) => signature(function),
        Item::Property(property) => property_text(property),
        Item::TypeAlias(alias) => format!("typealias {} = {}", alias.name, ty(&alias.aliased_type)),
        Item::Module(module) => panic!("Kotlin source declares no module: {module:?}"),
    };
    tree.items.iter().map(text).collect::<Vec<_>>().join("; ")
}
