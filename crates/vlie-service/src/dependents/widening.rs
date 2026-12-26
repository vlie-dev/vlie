// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Widen the dependent search through declarations whose signatures may change
//! as a result of a change elsewhere, without inferring their types.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::FileId;
use vlie_def::{DeclarationNodeTable, ImportItem, TypeRef};
use vlie_parser::ast::kotlin::{HasExpr, HasExprs, KtFunDecl, KtPropertyDecl};
use vlie_parser::{AstNode, SyntaxNode};
use vlie_salsa::{Db, DeclOrigin, SourceFile};

use crate::declarations::each::declared;
use crate::word_filter::{filter_word, words};

use super::{Seeds, facade_name};

/// Process each new spelling and potential SAM name once. A name already
/// visited as an ordinary spelling can later become a potential SAM name.
/// The two finite sets and the visited type identities bound even cycles
/// in erroneous hierarchies and mutually inferred properties.
pub(super) fn widen(
    db: &dyn Db,
    workspace: &[(FileId, SourceFile)],
    seeds: &mut Seeds,
) -> FxHashSet<FileId> {
    let mut processed = FxHashSet::default();
    let mut processed_interfaces = FxHashSet::default();
    let mut visited_types = FxHashSet::default();
    let mut subtype_files = FxHashSet::default();
    loop {
        let names: FxHashSet<_> = seeds.names.difference(&processed).cloned().collect();
        let interfaces: FxHashSet<_> = seeds
            .interfaces
            .difference(&processed_interfaces)
            .cloned()
            .collect();
        if names.is_empty() && interfaces.is_empty() {
            return subtype_files;
        }
        let mut probes: Vec<_> = names.union(&interfaces).cloned().collect();
        probes.sort_unstable();
        for &(_, file) in workspace {
            db.unwind_if_revision_cancelled();
            if !crate::may_spell(db, file, &probes) {
                continue;
            }
            for tid in crate::hierarchy::file_named_types(db, file) {
                if tid
                    .fqn(db)
                    .class_path
                    .last()
                    .is_some_and(|name| names.contains(name))
                    && visited_types.insert(tid)
                {
                    for subtype in crate::hierarchy::subtypes(db, tid) {
                        if let DeclOrigin::Source(id) | DeclOrigin::Anonymous { file: id, .. } =
                            subtype.origin(db)
                        {
                            subtype_files.insert(id);
                        }
                        if let DeclOrigin::Source(_) = subtype.origin(db)
                            && let Some(name) = subtype.fqn(db).class_path.last()
                        {
                            seeds.names.insert(name.clone());
                        }
                    }
                }
            }
            widen_file(db, file, &names, &interfaces, seeds);
        }
        processed.extend(names);
        processed_interfaces.extend(interfaces);
    }
}

fn widen_file(
    db: &dyn Db,
    file: SourceFile,
    names: &FxHashSet<SmolStr>,
    interfaces: &FxHashSet<SmolStr>,
    seeds: &mut Seeds,
) {
    let language = file.language(db);
    let tree = vlie_def::queries::item_tree(db, file);
    let path = file.path(db);
    let facade = facade_name(tree, language, path);
    let names = file_names(names, &tree.imports);
    let interfaces = file_names(interfaces, &tree.imports);
    // The resolved hierarchy alone loses an edge when its base is deleted
    // or malformed. Keep the spelled edges as conservative candidates, and
    // follow Kotlin type aliases as well.
    let mut nodes = None;
    for declaration in declared(tree) {
        let is_type = declaration.is_type()
            && (names.contains(declaration.name.as_str())
                || declaration
                    .supertype_refs()
                    .iter()
                    .any(|ty| mentions_type(ty, &names)));
        let takes_interface = !interfaces.is_empty()
            && declaration
                .parameter_types()
                .iter()
                .any(|ty| mentions_type(ty, &interfaces));
        let inferred =
            !names.is_empty() && language.is_kotlin() && declaration.has_inferred_value() && {
                let nodes = nodes.get_or_insert_with(|| {
                    let root = vlie_parser::queries::full_cst(db, file).cst();
                    DeclarationNodeTable::new(&root, language)
                });
                nodes
                    .get(declaration.id)
                    .is_some_and(|node| mentions_in_value(node, &names))
            };
        if is_type || takes_interface || inferred {
            seeds.add_declaration(path, &declaration, language, facade.as_ref());
        }
    }
}

/// In a file an import alias can spell a name in the worklist. Preserve the
/// same convention-word normalization as the workspace word filter.
fn file_names(names: &FxHashSet<SmolStr>, imports: &[ImportItem]) -> FxHashSet<SmolStr> {
    let mut local = names.clone();
    local.extend(names.iter().map(|name| SmolStr::new(filter_word(name))));
    for import in imports {
        let (name, alias) = match import {
            ImportItem::Named {
                path,
                alias: Some(alias),
            } => (path.last(), alias),
            ImportItem::StaticNamed {
                member,
                alias: Some(alias),
                ..
            } => (Some(member), alias),
            _ => continue,
        };
        if name.is_some_and(|name| names.contains(name.as_str())) {
            local.insert(alias.as_str().into());
            local.insert(filter_word(alias.as_str()).into());
        }
    }
    local
}

/// Look through parameter type wrappers, including Java varargs and bounds.
fn mentions_type(ty: &TypeRef, names: &FxHashSet<SmolStr>) -> bool {
    let mut pending = vec![ty];
    while let Some(ty) = pending.pop() {
        match ty.unannotated() {
            TypeRef::Named {
                name,
                type_args,
                qualifier_args,
                ..
            } => {
                if names.contains(name.as_str()) {
                    return true;
                }
                pending.extend(type_args);
                pending.extend(qualifier_args.iter().flat_map(|args| args.iter()));
            }
            TypeRef::TypeVariable { name, .. } => {
                if names.contains(name.as_str()) {
                    return true;
                }
            }
            TypeRef::Function {
                context,
                receiver,
                params,
                ret,
                ..
            } => {
                pending.extend(context);
                pending.extend(receiver.iter().map(Box::as_ref));
                pending.extend(params);
                pending.push(ret);
            }
            TypeRef::Array { element, .. } | TypeRef::DefinitelyNonNull(element) => {
                pending.push(element);
            }
            TypeRef::Intersection(types) => pending.extend(types),
            TypeRef::Wildcard {
                bound: Some((_, ty)),
            } => pending.push(ty),
            _ => {}
        }
    }
    false
}

/// An initializer, delegate, or expression body can contribute to an inferred type.
/// Scan the value itself, so a signature, another declaration in the same
/// file, or a block-bodied function cannot create an inferred-type edge.
fn mentions_in_value(node: &SyntaxNode, names: &FxHashSet<SmolStr>) -> bool {
    let mut values = Vec::new();
    if let Some(function) = KtFunDecl::cast(node.clone()) {
        values.extend(function.exprs().map(|expr| expr.syntax().clone()));
    } else if let Some(property) = KtPropertyDecl::cast(node.clone()) {
        values.extend(property.expr().map(|expr| expr.syntax().clone()));
        if let Some(delegate) = property.property_delegate() {
            // The `by` token contributes the delegate convention names to
            // the word filter, so the complete delegate is the value here.
            values.push(delegate.syntax().clone());
        }
        values.extend(
            property
                .backing_fields()
                .filter_map(|field| field.expr())
                .map(|expr| expr.syntax().clone()),
        );
        if let Some(getter) = property.getter() {
            values.extend(getter.exprs().map(|expr| expr.syntax().clone()));
        }
    }
    values.iter().any(|value| {
        let text = value.text().to_string();
        words(&text, vlie_common::Language::Kotlin)
            .into_iter()
            .any(|word| names.contains(filter_word(word)))
    })
}
