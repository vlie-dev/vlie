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
use vlie_common::{Language, SyntaxKind};
use vlie_def::{ClassItem, ClassKind, ImportItem, Item, ItemTree, MemberItem, ParamItem};
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::{AvailabilityLevel, Db, SourceFile};

use super::{Arguments, Signature, SignatureHelp, argument_name, best_fit, render_signature};
use crate::render::TypeArguments;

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
    let named = argument_name(&arguments.node, arguments.active);
    let own = vlie_def::queries::item_tree(db, file);
    let mut overloads = Vec::new();
    overloads_in(own, &name, &callee, kotlin, &mut overloads);
    if overloads.is_empty() && level >= AvailabilityLevel::FullyParsed {
        // The workspace files that declare the name the callee is found by.
        let (declared, callee) = match callee {
            Callee::Member(class) => (class.clone(), Callee::Member(class)),
            Callee::Constructor(class) => (class.clone(), Callee::Constructor(class)),
            // Another file has no class around the call; it gives top-level
            // functions and constructors alone.
            Callee::Unqualified(_) => (name.clone(), Callee::Unqualified(Vec::new())),
            // The class around the call is in this file.
            Callee::This(_) => return None,
        };
        for id in crate::workspace_symbols::declaring_files(db, &declared) {
            if id == file.file_id(db) {
                continue;
            }
            let Some(source) = db.lookup_file(id) else {
                continue;
            };
            let tree = vlie_def::queries::item_tree(db, source);
            if sees(own, tree, &declared) {
                overloads_in(tree, &name, &callee, kotlin, &mut overloads);
            }
        }
    }
    let candidates: Vec<(Signature, Option<usize>)> = overloads
        .iter()
        .map(|params| {
            let position = named
                .as_ref()
                .and_then(|n| params.iter().position(|p| p.name.as_str() == n));
            let params: Vec<_> = params
                .iter()
                .map(|p| (Some(p.name.to_string()), p.type_ref.clone()))
                .collect();
            (
                render_signature(&name, &params, kotlin, &TypeArguments::default()),
                position,
            )
        })
        .collect();
    let fits = |i: usize| named.is_none() || candidates[i].1.is_some();
    let signatures: Vec<Signature> = candidates.iter().map(|(s, _)| s.clone()).collect();
    let active_signature = best_fit(&signatures, arguments, fits)?;
    let active_parameter = candidates[active_signature].1.unwrap_or(arguments.active);
    Some(SignatureHelp {
        signatures,
        active_signature,
        active_parameter,
    })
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
            .find(|node| crate::navigation::is_type_arguments(node.kind()))?;
        name = previous(&type_arguments.first_token()?)?;
    }
    if name.kind() != SyntaxKind::IDENT {
        return None;
    }
    let text = SmolStr::new(vlie_parser::identifier_name(name.text()));
    if arguments.parent()?.kind() == SyntaxKind::NEW_EXPR {
        return Some((text.clone(), Callee::Constructor(text)));
    }
    let enclosing = crate::navigation::enclosing_class_path(&name);
    let Some(separator) = previous(&name).filter(|t| matches!(t.text(), "." | "?." | "::")) else {
        return Some((text, Callee::Unqualified(enclosing)));
    };
    if separator.text() == "::" {
        return None;
    }
    let qualifier = previous(&separator)?;
    let callee = match (qualifier.kind(), qualifier.text()) {
        (_, "this") => Callee::This(enclosing),
        (SyntaxKind::IDENT, class) => Callee::Member(class.into()),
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

/// Whether a file with tree `caller` sees `name` that the file with tree
/// `other` declares at its top level: the two share a package, or the
/// caller imports the name or the other file's whole package.
fn sees(caller: &ItemTree, other: &ItemTree, name: &str) -> bool {
    let package = |tree: &ItemTree| -> Vec<SmolStr> {
        tree.package.as_ref().map_or_else(Vec::new, |p| {
            p.segments().iter().map(|s| s.as_str().into()).collect()
        })
    };
    let declared_in = package(other);
    if package(caller) == declared_in {
        return true;
    }
    let names = |path: &[vlie_def::Name]| -> Vec<SmolStr> {
        path.iter().map(|s| s.as_str().into()).collect()
    };
    caller.imports.iter().any(|import| match import {
        ImportItem::Named { path, .. } => {
            let path = names(path);
            path.split_last()
                .is_some_and(|(last, package)| last == name && package == declared_in)
        }
        ImportItem::Star { path, .. } => names(path) == declared_in,
        _ => false,
    })
}
