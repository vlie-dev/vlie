// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Widen the dependent search through declarations whose signatures may change
//! as a result of a change elsewhere, without inferring their types.

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_common::FileId;
use vlie_def::{DeclarationNodeTable, ImportItem, ItemTree, TypeRef};
use vlie_parser::ast::kotlin::{HasExpr, HasExprs, KtFunDecl, KtPropertyDecl};
use vlie_parser::{AstNode, SyntaxNode};
use vlie_resolve::word_filter::{filter_word, words};
use vlie_salsa::{Db, DeclOrigin, SourceFile};

use crate::declarations::each::{SpellingContext, declared};

use super::{Seeds, facade_name};

/// The declared simple name each import alias of `tree` stands for.
pub(super) fn import_aliases(tree: &ItemTree) -> FxHashMap<&str, &str> {
    tree.imports
        .iter()
        .filter_map(|import| match import {
            ImportItem::Named {
                path,
                alias: Some(alias),
            } => Some((alias.as_str(), path.last()?.as_str())),
            _ => None,
        })
        .collect()
}

/// Add the simple name of each named supertype in `refs` to `out`, together
/// with the name it aliases when spelled through a Kotlin import alias.
pub(super) fn add_supertype_names<'a>(
    refs: impl IntoIterator<Item = &'a TypeRef>,
    aliases: &FxHashMap<&str, &str>,
    out: &mut FxHashSet<SmolStr>,
) {
    for ty in refs {
        if let TypeRef::Named { name, .. } = ty.unannotated() {
            let name = name.as_str();
            if !name.is_empty() {
                out.insert(name.into());
                if let Some(&aliased) = aliases.get(name)
                    && !aliased.is_empty()
                {
                    out.insert(aliased.into());
                }
            }
        }
    }
}

/// One worklist wave of newly discovered names to widen from.
struct Delta {
    names: FxHashSet<SmolStr>,
    interfaces: FxHashSet<SmolStr>,
    type_headers: FxHashSet<SmolStr>,
    sealed_supertypes: FxHashSet<SmolStr>,
}

impl Delta {
    fn is_empty(&self) -> bool {
        self.names.is_empty()
            && self.interfaces.is_empty()
            && self.type_headers.is_empty()
            && self.sealed_supertypes.is_empty()
    }

    fn probes(&self) -> Vec<SmolStr> {
        let mut probes: Vec<_> = self
            .names
            .iter()
            .chain(&self.interfaces)
            .chain(&self.type_headers)
            .chain(&self.sealed_supertypes)
            .cloned()
            .collect();
        probes.sort_unstable();
        probes.dedup();
        probes
    }
}

/// Process each new spelling, potential SAM name, changed type header, and
/// candidate sealed supertype once. Each finite worklist and visited type
/// identity set bounds even cycles in erroneous hierarchies and mutually
/// inferred properties.
pub(super) fn widen(
    db: &dyn Db,
    workspace: &[(FileId, SourceFile)],
    seeds: &mut Seeds,
) -> FxHashSet<FileId> {
    let mut processed = FxHashSet::default();
    let mut processed_interfaces = FxHashSet::default();
    let mut processed_type_headers = FxHashSet::default();
    let mut processed_sealed = FxHashSet::default();
    let mut visited_types = FxHashSet::default();
    let mut visited_type_headers = FxHashSet::default();
    let mut visited_sealed = FxHashSet::default();
    let mut subtype_files = FxHashSet::default();
    loop {
        let delta = Delta {
            names: seeds.names.difference(&processed).cloned().collect(),
            interfaces: seeds
                .interfaces
                .difference(&processed_interfaces)
                .cloned()
                .collect(),
            type_headers: seeds
                .type_headers
                .difference(&processed_type_headers)
                .cloned()
                .collect(),
            sealed_supertypes: seeds
                .sealed_supertypes
                .difference(&processed_sealed)
                .cloned()
                .collect(),
        };
        if delta.is_empty() {
            return subtype_files;
        }
        let probes = delta.probes();
        for &(_, file) in workspace {
            db.unwind_if_revision_cancelled();
            if !crate::may_spell(db, file, &probes) {
                continue;
            }
            let tree = vlie_def::queries::item_tree(db, file);
            let aliases = import_aliases(tree);
            for tid in vlie_infer::file_named_types(db, file) {
                let fqn = tid.fqn(db);
                let Some(name) = fqn.class_path.last() else {
                    continue;
                };
                let expand_names = delta.names.contains(name) && visited_types.insert(tid);
                let expand_headers =
                    delta.type_headers.contains(name) && visited_type_headers.insert(tid);
                let sealed_class = if delta.sealed_supertypes.contains(name) {
                    sealed_class_item(tree, &fqn.class_path)
                } else {
                    None
                };
                let expand_sealed = sealed_class.is_some() && visited_sealed.insert(tid);
                if expand_names || expand_headers || expand_sealed {
                    for subtype in crate::hierarchy::subtypes(db, tid) {
                        if let DeclOrigin::Source(id)
                        | DeclOrigin::Anonymous { file: id, .. }
                        | DeclOrigin::Local { file: id, .. } = subtype.origin(db)
                        {
                            subtype_files.insert(id);
                        }
                        if let DeclOrigin::Source(_) = subtype.origin(db)
                            && let Some(sub_name) = subtype.fqn(db).class_path.last()
                        {
                            seeds.names.insert(sub_name.clone());
                            if expand_headers {
                                seeds.type_headers.insert(sub_name.clone());
                            }
                        }
                    }
                }
                if expand_sealed && let Some(class) = sealed_class {
                    add_supertype_names(
                        class.superclass.iter().chain(class.interfaces.iter()),
                        &aliases,
                        &mut seeds.sealed_supertypes,
                    );
                }
            }
            widen_file(db, file, tree, &aliases, &delta, seeds);
        }
        processed.extend(delta.names);
        processed_interfaces.extend(delta.interfaces);
        processed_type_headers.extend(delta.type_headers);
        processed_sealed.extend(delta.sealed_supertypes);
    }
}

fn sealed_class_item<'t>(
    tree: &'t ItemTree,
    class_path: &[SmolStr],
) -> Option<&'t vlie_def::ClassItem> {
    let loc = vlie_def::locate_class_path(tree, class_path)?;
    let class = vlie_def::navigate_class_item(tree, &loc)?;
    class.modifiers.is_sealed().then_some(class)
}

fn widen_file(
    db: &dyn Db,
    file: SourceFile,
    tree: &ItemTree,
    aliases: &FxHashMap<&str, &str>,
    delta: &Delta,
    seeds: &mut Seeds,
) {
    let language = file.language(db);
    let path = file.path(db);
    let facade = facade_name(tree, language, path);
    let module = super::module_name(db, file);
    let context = SpellingContext {
        language,
        facade: facade.as_ref(),
        module: module.as_deref(),
    };
    let names = file_names(&delta.names, &tree.imports);
    let interfaces = file_names(&delta.interfaces, &tree.imports);
    let type_headers = file_names(&delta.type_headers, &tree.imports);
    let sealed_supertypes = file_names(&delta.sealed_supertypes, &tree.imports);
    // The resolved hierarchy alone loses an edge when its base is deleted
    // or malformed. Keep the spelled edges as conservative candidates, and
    // follow Kotlin type aliases as well.
    let mut nodes = None;
    for declaration in declared(tree) {
        if !sealed_supertypes.is_empty()
            && declaration.is_alias()
            && sealed_supertypes.contains(declaration.name.as_str())
        {
            add_supertype_names(
                declaration.supertype_refs(),
                aliases,
                &mut seeds.sealed_supertypes,
            );
        }
        let is_header_subtype = !type_headers.is_empty()
            && declaration.is_type()
            && declaration
                .supertype_refs()
                .iter()
                .any(|ty| mentions_type(ty, &type_headers));
        if is_header_subtype && !declaration.name.as_str().is_empty() {
            seeds.type_headers.insert(declaration.name.as_str().into());
        }
        let is_type = declaration.is_type()
            && (names.contains(declaration.name.as_str())
                || declaration
                    .supertype_refs()
                    .iter()
                    .any(|ty| mentions_type(ty, &names)));
        let has_changed_declared_type = !type_headers.is_empty()
            && mentions_through_bounds(
                &declaration.declared_types(),
                &declaration.type_param_scopes(language),
                &type_headers,
            );
        let takes_interface = !interfaces.is_empty()
            && mentions_through_bounds(
                &declaration.parameter_types(),
                &declaration.type_param_scopes(language),
                &interfaces,
            );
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
        if is_type || is_header_subtype || has_changed_declared_type || takes_interface || inferred
        {
            seeds.add_declaration(path, &declaration, &context);
        }
    }
}

/// Whether any type in `types` spells a name in `targets`, directly or
/// through a cycle-safe chain of bounded type parameters resolved in their
/// lexical scopes (`scopes`, innermost to outermost).
fn mentions_through_bounds(
    types: &[&TypeRef],
    scopes: &[&[vlie_def::TypeParam]],
    targets: &FxHashSet<SmolStr>,
) -> bool {
    if types.is_empty() {
        return false;
    }
    let mut pending: Vec<(&TypeRef, usize)> = types.iter().map(|&ty| (ty, 0)).collect();
    let mut visited: FxHashSet<(usize, usize)> = FxHashSet::default();
    while let Some((ty, depth)) = pending.pop() {
        match ty.unannotated() {
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                qualifier_args,
                ..
            } => {
                if targets.contains(name.as_str()) {
                    return true;
                }
                if qualifier.is_empty()
                    && type_args.is_empty()
                    && let Some((scope_index, param_index)) =
                        find_type_param(scopes, depth, name.as_str())
                    && visited.insert((scope_index, param_index))
                {
                    for bound in &scopes[scope_index][param_index].bounds {
                        pending.push((bound, scope_index));
                    }
                }
                for arg in type_args {
                    pending.push((arg, depth));
                }
                for args in qualifier_args {
                    for arg in args {
                        pending.push((arg, depth));
                    }
                }
            }
            TypeRef::TypeVariable { name, .. } => {
                if targets.contains(name.as_str()) {
                    return true;
                }
                if let Some((scope_index, param_index)) =
                    find_type_param(scopes, depth, name.as_str())
                    && visited.insert((scope_index, param_index))
                {
                    for bound in &scopes[scope_index][param_index].bounds {
                        pending.push((bound, scope_index));
                    }
                }
            }
            TypeRef::Function {
                context,
                receiver,
                params,
                ret,
                ..
            } => {
                for ty in context {
                    pending.push((ty, depth));
                }
                if let Some(ty) = receiver {
                    pending.push((ty, depth));
                }
                for ty in params {
                    pending.push((ty, depth));
                }
                pending.push((ret, depth));
            }
            TypeRef::Array { element, .. } | TypeRef::DefinitelyNonNull(element) => {
                pending.push((element, depth));
            }
            TypeRef::Wildcard {
                bound: Some((_, inner)),
            } => pending.push((inner, depth)),
            TypeRef::Intersection(bounds) => {
                for bound in bounds {
                    pending.push((bound, depth));
                }
            }
            TypeRef::Primitive(_)
            | TypeRef::Wildcard { bound: None }
            | TypeRef::Annotated { .. }
            | TypeRef::Error => {}
        }
    }
    false
}

fn find_type_param(
    scopes: &[&[vlie_def::TypeParam]],
    start_scope: usize,
    name: &str,
) -> Option<(usize, usize)> {
    scopes[start_scope..]
        .iter()
        .enumerate()
        .find_map(|(rel, scope)| {
            scope
                .iter()
                .position(|param| param.name.as_str() == name)
                .map(|param_index| (start_scope + rel, param_index))
        })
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
