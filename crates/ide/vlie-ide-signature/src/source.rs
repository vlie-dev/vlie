// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Signature help before inference (SPC-0310): the overloads the syntax
//! tree and the item trees name, from the open file at `OpenFilesParsed`
//! and from the workspace's files too at `FullyParsed`.
//!
//! The syntax tree tells whom a call names only as far as its qualifier
//! goes: an unqualified call names a method of a class around it, a
//! top-level function or, in Kotlin, a class's constructor; `this.f()` a
//! method of the innermost class; `Lib.f()` a method of a class named
//! `Lib`; and `new Lib()` a constructor of it. A call on any other
//! receiver needs the receiver's type, which only inference gives, so it
//! gets no help rather than another class's overloads (REQ-1369).

use smol_str::SmolStr;
use vlie_binary_declarations::KotlinValueParam;
use vlie_core::Language;
use vlie_item_tree::{
    ClassItem, ClassKind, ImportItem, Item, ItemTree, MemberItem, Modifiers, ParamItem, TypeRef,
};
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{AvailabilityLevel, Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;

use super::arguments::{Arguments, Lambda, Parameters};
use super::{Overload, SignatureHelp, help, render_signature};
use vlie_ide_declaration_rendering::render::{TypeArguments, array_element};

/// Whom a call names, as far as its syntax tells.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Callee {
    /// `f(1)`: a method of a class around the call, whose names, outermost
    /// first, it holds, or a top-level function, or in Kotlin a class's
    /// constructor.
    Unqualified(Vec<SmolStr>),
    /// `this.f(1)`: a method of the innermost class around the call, whose
    /// path it holds.
    This(Vec<SmolStr>),
    /// `Lib.f(1)`: a method of a class named `Lib` or of its companion.
    Member(SmolStr),
    /// `new Lib(1)`: a constructor of a class named `Lib`.
    Constructor(SmolStr),
}

/// Signature help at a call before inference: the overloads `file`'s own
/// declarations give, and at `FullyParsed`, when it declares none, those of
/// the workspace files the caller sees.
pub(super) fn source_help(
    db: &dyn Db,
    file: SourceFile,
    arguments: &Arguments,
    level: AvailabilityLevel,
) -> Option<SignatureHelp> {
    let (name, callee) = callee(&arguments.node)?;
    let kotlin = file.language(db) != Language::Java;
    let own = vlie_item_tree::queries::item_tree(db, file);
    let mut overloads = Vec::new();
    let mut add = |tree, lookup: &str, callee: &Callee, java: bool| {
        let mut found = Vec::new();
        overloads_in(tree, lookup, callee, kotlin, &mut found);
        overloads.extend(
            found
                .into_iter()
                .map(|params| overload(lookup, params, java, kotlin)),
        );
        !overloads.is_empty()
    };
    let mut found = add(own, &name, &callee, !kotlin);
    if !found && kotlin {
        let own_pkg = own.package.as_ref().map_or(&[][..], |p| &p.0[..]);
        let same_pkg = |pkg: &[SmolStr]| {
            pkg.iter()
                .map(SmolStr::as_str)
                .eq(own_pkg.iter().map(vlie_item_tree::Name::as_str))
        };
        match &callee {
            Callee::Unqualified(_) => {
                if let Some((pkg, original)) = resolve_alias(own, &name)
                    && same_pkg(&pkg)
                {
                    found = add(own, &original, &Callee::Unqualified(Vec::new()), false);
                }
            }
            Callee::Member(class) => {
                if let Some((pkg, original)) = resolve_alias(own, class)
                    && same_pkg(&pkg)
                {
                    found = add(own, &name, &Callee::Member(original), false);
                }
            }
            _ => {}
        }
    }
    if !found && level >= AvailabilityLevel::FullyParsed {
        // The workspace files that declare the name the callee is found by.
        let (declared, written_target, lookup, callee) = match callee {
            Callee::Member(class) => {
                if let Some((_pkg, original)) = resolve_alias(own, &class) {
                    (
                        original.clone(),
                        class,
                        name.clone(),
                        Callee::Member(original),
                    )
                } else {
                    (
                        class.clone(),
                        class.clone(),
                        name.clone(),
                        Callee::Member(class),
                    )
                }
            }
            Callee::Constructor(class) => {
                if let Some((_pkg, original)) = resolve_alias(own, &class) {
                    (
                        original.clone(),
                        class,
                        original.clone(),
                        Callee::Constructor(original),
                    )
                } else {
                    (
                        class.clone(),
                        class.clone(),
                        name.clone(),
                        Callee::Constructor(class),
                    )
                }
            }
            // Another file has no class around the call; it gives top-level
            // functions and constructors alone.
            Callee::Unqualified(_) => {
                if let Some((_pkg, original)) = resolve_alias(own, &name) {
                    (
                        original.clone(),
                        name.clone(),
                        original,
                        Callee::Unqualified(Vec::new()),
                    )
                } else {
                    (
                        name.clone(),
                        name.clone(),
                        name.clone(),
                        Callee::Unqualified(Vec::new()),
                    )
                }
            }
            // The class around the call is in this file.
            Callee::This(_) => return None,
        };
        for id in vlie_ide_symbol_search::workspace_symbols::declaring_files(db, &declared) {
            if id == file.file_id(db) {
                continue;
            }
            let Some(source) = db.lookup_file(id) else {
                continue;
            };
            let tree = vlie_item_tree::queries::item_tree(db, source);
            if sees(own, tree, &declared, &written_target) {
                add(
                    tree,
                    &lookup,
                    &callee,
                    source.language(db) == Language::Java,
                );
            }
        }
    }
    help(overloads, arguments, None)
}

/// The overload a declaration with `params` is, called from Kotlin or from
/// Java.
fn overload(name: &str, params: &[ParamItem], java: bool, kotlin: bool) -> Overload {
    let vararg = params
        .iter()
        .position(|p| p.modifiers.contains(Modifiers::VARARG))
        .filter(|&index| kotlin || index + 1 == params.len());
    let written: Vec<_> = params
        .iter()
        .enumerate()
        .map(|(index, p)| {
            // Java declares the array, Kotlin its element.
            let ty = if java && vararg == Some(index) {
                array_element(&p.type_ref)
            } else {
                &p.type_ref
            };
            (Some(p.name.to_string()), ty.clone())
        })
        .collect();
    let signature = render_signature(name, &written, vararg, kotlin, &TypeArguments::default());
    // Kotlin names only the parameters that Kotlin declares.
    let named = kotlin && !java;
    let declared = params
        .iter()
        .enumerate()
        .map(|(index, p)| KotlinValueParam {
            name: if named {
                p.name.as_str().into()
            } else {
                SmolStr::default()
            },
            has_default: named && p.has_default(),
            is_vararg: vararg == Some(index),
        })
        .collect();
    // Any other type can be an alias of a function type.
    let lambda = match params.last().map(|p| p.type_ref.unannotated()) {
        Some(TypeRef::Function { .. }) => Lambda::Taken,
        Some(_) => Lambda::Unknown,
        None => Lambda::Refused,
    };
    Overload {
        signature,
        parameters: Parameters::new(declared, lambda),
    }
}

/// The callee's name and whom it names, for the call `arguments` closes.
fn callee(arguments: &SyntaxNode) -> Option<(SmolStr, Callee)> {
    let open = arguments.first_token()?;
    let mut name = previous(&open)?;
    // Type arguments in `new Box<T>(...)` and Kotlin `f<T>(...)` sit
    // between the name and the opening parenthesis.
    if name.text().ends_with('>') {
        let type_arguments = name
            .parent_ancestors()
            .find(|node| vlie_ide_symbol_queries::navigation::is_type_arguments(node.kind()))?;
        name = previous(&type_arguments.first_token()?)?;
    }
    if name.kind() != SyntaxKind::IDENT {
        return None;
    }
    let text = SmolStr::new(vlie_parse_queries::identifier_name(name.text()));
    if arguments.parent()?.kind() == SyntaxKind::NEW_EXPR {
        return Some((text.clone(), Callee::Constructor(text)));
    }
    let enclosing = vlie_ide_symbol_queries::navigation::enclosing_class_path(&name);
    let Some(separator) = previous(&name).filter(|t| matches!(t.text(), "." | "?." | "::")) else {
        return Some((text, Callee::Unqualified(enclosing)));
    };
    if separator.text() == "::" {
        return None;
    }
    let qualifier = previous(&separator)?;
    let callee = match (qualifier.kind(), qualifier.text()) {
        (_, "this") => Callee::This(enclosing),
        (SyntaxKind::IDENT, class) => {
            Callee::Member(SmolStr::new(vlie_parse_queries::identifier_name(class)))
        }
        // `super.f()`, `a().f()` or `xs[0].f()`: a receiver only
        // inference types.
        _ => return None,
    };
    Some((text, callee))
}

/// The token before `token`, trivia aside.
fn previous(token: &SyntaxToken) -> Option<SyntaxToken> {
    std::iter::successors(token.prev_token(), SyntaxToken::prev_token)
        .find(|t| !t.kind().is_trivia())
}

/// Add to `found` the parameters of every overload `tree` declares that a
/// call to `name` naming `callee` can call, in declaration order.
fn overloads_in<'t>(
    tree: &'t ItemTree,
    name: &str,
    callee: &Callee,
    kotlin: bool,
    found: &mut Vec<&'t [ParamItem]>,
) {
    if matches!(callee, Callee::Unqualified(_)) {
        for item in &tree.items {
            if let Item::Function(f) = item
                && f.name.as_str() == name
            {
                found.push(&f.params);
            }
        }
    }
    for (path, class) in classes(tree) {
        let own_name = path.last().map(SmolStr::as_str);
        // A companion's members are called through its class's name.
        let through = if class.kind == ClassKind::CompanionObject {
            &path[..path.len().saturating_sub(1)]
        } else {
            &path[..]
        };
        let methods = match callee {
            Callee::Unqualified(enclosing) => !through.is_empty() && enclosing.starts_with(through),
            Callee::This(enclosing) => !path.is_empty() && enclosing[..] == path[..],
            Callee::Member(qualifier) => through.last() == Some(qualifier),
            Callee::Constructor(_) => false,
        };
        let constructors = match callee {
            Callee::Constructor(class) => own_name == Some(class.as_str()),
            // A Kotlin class is built by a call of its name.
            Callee::Unqualified(_) => kotlin && own_name == Some(name),
            Callee::This(_) | Callee::Member(_) => false,
        };
        for member in &class.members {
            match member {
                MemberItem::Method(f) if methods && f.name.as_str() == name => {
                    found.push(&f.params);
                }
                MemberItem::Constructor(c) if constructors => found.push(&c.params),
                _ => {}
            }
        }
    }
}

/// Every class `tree` declares, nested ones included, each with the names
/// of the classes from the outermost to it, in declaration order level by
/// level. An unnamed class adds an empty name.
fn classes(tree: &ItemTree) -> Vec<(Vec<SmolStr>, &ClassItem)> {
    let path_of = |outer: &[SmolStr], class: &ClassItem| {
        let mut path = outer.to_vec();
        path.push(
            class
                .name
                .as_ref()
                .map_or_else(SmolStr::default, |n| n.as_str().into()),
        );
        path
    };
    let mut found: Vec<(Vec<SmolStr>, &ClassItem)> = tree
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Class(class) => Some((path_of(&[], class), &**class)),
            _ => None,
        })
        .collect();
    let mut next = 0;
    while next < found.len() {
        let (path, class) = (found[next].0.clone(), found[next].1);
        for member in &class.members {
            if let MemberItem::Nested(nested) = member {
                found.push((path_of(&path, nested), &**nested));
            }
        }
        next += 1;
    }
    found
}

/// The `(package, original_name)` imported under `alias_name` in `caller`, if
/// any.
fn resolve_alias(caller: &ItemTree, alias_name: &str) -> Option<(Vec<SmolStr>, SmolStr)> {
    caller.imports.iter().find_map(|import| match import {
        ImportItem::Named {
            path,
            alias: Some(alias),
        } if alias.as_str() == alias_name => {
            let (last, package) = path.split_last()?;
            Some((
                package.iter().map(|s| s.as_str().into()).collect(),
                SmolStr::new(last.as_str()),
            ))
        }
        _ => None,
    })
}

/// Whether a file with tree `caller` sees `declared` (written as `written` in
/// `caller`) that the file with tree `other` declares at its top level: the two
/// share a package, or the caller imports the name (optionally under an alias)
/// or the other file's whole package.
fn sees(caller: &ItemTree, other: &ItemTree, declared: &str, written: &str) -> bool {
    let package = |tree: &ItemTree| -> Vec<SmolStr> {
        tree.package.as_ref().map_or_else(Vec::new, |p| {
            p.segments().iter().map(|s| s.as_str().into()).collect()
        })
    };
    let declared_in = package(other);
    if declared == written && package(caller) == declared_in {
        return true;
    }
    let names = |path: &[vlie_item_tree::Name]| -> Vec<SmolStr> {
        path.iter().map(|s| s.as_str().into()).collect()
    };
    caller.imports.iter().any(|import| match import {
        ImportItem::Named { path, alias } => {
            let path = names(path);
            let visible_as = alias
                .as_ref()
                .map(vlie_item_tree::Name::as_str)
                .or_else(|| path.last().map(SmolStr::as_str));
            path.split_last().is_some_and(|(last, package)| {
                last == declared && visible_as == Some(written) && package == declared_in
            })
        }
        ImportItem::Star { path, .. } => declared == written && names(path) == declared_in,
        _ => false,
    })
}
