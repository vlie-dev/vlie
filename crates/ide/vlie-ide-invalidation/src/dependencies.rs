// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The declaration graph: which files' declarations a file can resolve
//! against, and one fingerprint of them all (SPC-0270).
//!
//! A file resolves against the declarations it names, the ones those name,
//! their supertypes included, and so on: `a.b().c()` reaches the class that
//! declares `c` through the declaration of `b`. The graph has a node for
//! each file's declarations and one for each name a file declares, and an
//! edge from a file to each declared name it spells and from a name to each
//! file that declares it. Files that reach each other, as a cyclic hierarchy
//! does, share a fingerprint.
//!
//! Some declarations are reached with no name in any source file: a class
//! file or an extension can name a workspace type, and an overload it
//! declares is chosen by that type's supertypes. Such a type is an implicit
//! dependency of every file, as `java.lang.Object` is, from the moment a
//! file declares it.
//!
//! A type that is reparented or deleted changes the fingerprint of each file
//! that reached it before and of each that reaches it now.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::FileId;
use vlie_extension_abi::qualified_name_candidates;
use vlie_item_tree::ImportItem;
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};
use vlie_type_model::{Type, TypeKind};
use xxhash_rust::xxh3::Xxh3;

use self::graph::{Condensation, Unordered};
use crate::declarations::{environment_fingerprint, hash_compiled_declarations};
use vlie_analysis_references::references::file_references;
use vlie_source_index::subtype_edges::{
    DeclarationLinks, NameKey, Subtype, file_links, file_type_edges, spelled_names,
};

/// Strongly connected components and the fingerprints of their dependency closures.
pub mod graph;

/// The workspace's declarations and the names that link them.
#[derive(Debug, Default, PartialEq, Eq)]
struct DeclarationGraph {
    /// The node of each file's declarations.
    files: FxHashMap<FileId, u32>,
    /// The node of each type name some file declares, nested ones included.
    types: FxHashMap<NameKey, u32>,
    /// The node of each Kotlin top-level function or property name.
    callables: FxHashMap<NameKey, u32>,
    /// The graph's components, with the fingerprint of all each reaches.
    closures: Condensation,
    /// The fingerprint of all the implicit files reach.
    implicit: u64,
    /// The components they reach.
    implicit_reach: Vec<bool>,
}

impl DeclarationGraph {
    /// The nodes a file that spells `names` starts from. A Java file can
    /// name no Kotlin function or property but through its facade's type.
    fn roots<'a>(&'a self, names: &'a [NameKey], kotlin: bool) -> impl Iterator<Item = u32> + 'a {
        names.iter().flat_map(move |name| {
            let callable = kotlin.then(|| self.callables.get(name)).flatten();
            self.types.get(name).into_iter().chain(callable).copied()
        })
    }
}

/// The declaration graph of the workspace. An edit inside a body leaves
/// every input equal, so only a declaration change builds it again.
#[salsa::tracked(returns(clone))]
fn declaration_graph(db: &dyn Db) -> Arc<DeclarationGraph> {
    #[cfg(feature = "test-utils")]
    graph::work_probe::record(|work| work.builds += 1);
    let sources: Vec<SourceFile> = db
        .workspace()
        .map(|w| w.files(db).to_vec())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|file| db.lookup_file(file))
        .collect();
    let named = NamedOutside::of(db);
    let mut graph = DeclarationGraph::default();
    let mut implicit = Vec::new();
    let mut own: Vec<u64> = Vec::with_capacity(sources.len());
    let mut successors: Vec<Vec<u32>> = vec![Vec::new(); sources.len()];
    let links: Vec<Arc<DeclarationLinks>> = sources.iter().map(|&s| file_links(db, s)).collect();
    // A file's node is its position, and the names' nodes follow the files'.
    for ((node, &source), links) in (0u32..).zip(&sources).zip(&links) {
        graph.files.insert(source.file_id(db), node);
        let mut hasher = Xxh3::new();
        hash_compiled_declarations(db, source, &mut hasher);
        own.push(hasher.digest());
        if links.implicit || named.any_of(db, source) {
            implicit.push(node);
        }
        for (names, nodes) in [
            (&links.types, &mut graph.types),
            (&links.callables, &mut graph.callables),
        ] {
            for &name in names {
                let name_node = *nodes.entry(name).or_insert_with(|| {
                    successors.push(Vec::new());
                    // The workspace holds fewer than 2^32 names, as every
                    // name is spelled at an offset of 32 bits.
                    (successors.len() - 1) as u32
                });
                successors[name_node as usize].push(node);
            }
        }
    }
    // Of two files that declare one name, lookup prefers the first, so a
    // name's own hash keeps their order.
    for declaring in &successors[sources.len()..] {
        let mut hasher = Xxh3::new();
        for &file in declaring {
            hasher.update(&own[file as usize].to_le_bytes());
        }
        own.push(hasher.digest());
    }
    for ((node, source), links) in sources.iter().enumerate().zip(&links) {
        let kotlin = source.language(db).is_kotlin();
        successors[node] = graph.roots(&links.uses, kotlin).collect();
    }
    graph.closures = Condensation::of(&successors, &own);
    let mut hashes = Unordered::default();
    for &node in &implicit {
        hashes.add(graph.closures.fingerprint(node));
    }
    let mut hasher = Xxh3::new();
    hashes.update(&mut hasher);
    graph.implicit = hasher.digest();
    graph.implicit_reach = graph.closures.reach(&implicit);
    Arc::new(graph)
}

/// What names a class without a source file spelling it.
struct NamedOutside {
    /// The classes the classpath declares and those its class files name.
    library: Option<(
        Arc<vlie_library_index::MergedClassIndex>,
        Arc<vlie_class_file::ClassReferences>,
    )>,
    /// The classes the extensions and their configuration name.
    extensions: Arc<FxHashSet<u64>>,
}

impl NamedOutside {
    fn of(db: &dyn Db) -> Self {
        NamedOutside {
            library: db.classpath().map(|classpath| {
                (
                    vlie_library_index::classpath_class_index(db, classpath),
                    vlie_library_index::classpath_class_references(db, classpath),
                )
            }),
            extensions: extension_class_names(db),
        }
    }

    /// Whether a class file or an extension can name a type `file` declares.
    /// The archives' references leave out the classes of the archive itself,
    /// and a JDK's all, so a type the classpath declares too counts as named.
    fn any_of(&self, db: &dyn Db, file: SourceFile) -> bool {
        if self.library.is_none() && self.extensions.is_empty() {
            return false;
        }
        file_type_edges(db, file).iter().any(|edges| {
            let (Subtype::Class(name) | Subtype::Alias(name)) = &edges.subtype;
            let key = vlie_class_file::top_level_class_key(name);
            self.extensions.contains(&key)
                || self.library.as_ref().is_some_and(|(declared, named)| {
                    named.may_name(key) || declared.location(&name.replace('/', ".")).is_some()
                })
        })
    }
}

/// The keys of the classes the loaded extensions and their configuration
/// files name: each dotted name in their descriptors or configuration text,
/// and each name it starts with, as `p.Log` starts `p.Log.of`.
#[salsa::tracked(returns(clone))]
fn extension_class_names(db: &dyn Db) -> Arc<FxHashSet<u64>> {
    let extension_names = db
        .active_extensions()
        .extensions
        .iter()
        .flat_map(|extension| extension.referenced_names.iter().map(|name| name.as_str()));
    let config_names = db.extension_config_files().into_iter().flat_map(|config| {
        config
            .files(db)
            .iter()
            .chain(config.imported(db).iter())
            .flat_map(|file| qualified_name_candidates(&file.text))
    });
    let mut keys = FxHashSet::default();
    for name in extension_names.chain(config_names) {
        let binary = name.replace('.', "/");
        let ends = binary.match_indices('/').map(|(at, _)| at);
        for end in ends.chain([binary.len()]) {
            if binary[..end].contains('/') {
                keys.insert(vlie_class_file::top_level_class_key(&binary[..end]));
            }
        }
    }
    Arc::new(keys)
}

/// The fingerprint of every declaration `file` can resolve against: its own
/// compilation, what the workspace is compiled with, the implicit files, and
/// the closure of each name it spells. A name no file declares adds nothing,
/// and declaring it later changes the fingerprint.
#[salsa::tracked(returns(clone))]
pub fn closure_fingerprint(db: &dyn Db, file: SourceFile) -> u64 {
    let graph = declaration_graph(db);
    let mut hasher = Xxh3::new();
    hasher.update(&environment_fingerprint(db).to_le_bytes());
    hasher.update(&graph.implicit.to_le_bytes());
    hash_compiled_declarations(db, file, &mut hasher);
    let kotlin = file.language(db).is_kotlin();
    for &name in &spelled_names(db, file) {
        for node in graph.roots(&[name], kotlin) {
            hasher.update(&name.bits().to_le_bytes());
            hasher.update(&graph.closures.fingerprint(node).to_le_bytes());
        }
    }
    hasher.digest()
}

/// Whether `file`'s references rest on a declaration its closure isn't known
/// to hold, so only the whole workspace's fingerprint covers them: a static
/// import of a workspace type's members, or a workspace type inference met
/// that the graph doesn't lead to within a bounded walk.
///
/// It is a query of its own because it reads the graph, which every
/// declaration change replaces, and its answer seldom changes with it.
#[salsa::tracked(returns(clone))]
pub fn has_untracked_dependency(db: &dyn Db, file: SourceFile) -> bool {
    let graph = declaration_graph(db);
    let imports = &vlie_item_tree::queries::item_tree(db, file).imports;
    let imports_members = imports.iter().any(|import| match import {
        ImportItem::StaticNamed { path, .. } | ImportItem::StaticStar { path } => path
            .iter()
            .any(|name| graph.types.contains_key(&NameKey::of(name.as_str()))),
        _ => false,
    });
    if imports_members {
        return true;
    }
    let view = vlie_analysis_symbols::navigation::view_of(db, file);
    let mut seen = met_classes(db, file);
    let mut nodes = FxHashSet::default();
    let own = file.file_id(db);
    for (symbol, _) in file_references(db, file).iter() {
        if let vlie_hir_queries::DefKind::TypeAlias(loc) = symbol {
            let declaring_file =
                vlie_declarations_kotlin::source_alias_item(db, *loc).map(|(declaring, _)| {
                    if declaring != own {
                        let Some(&node) = graph.files.get(&declaring) else {
                            return Err(());
                        };
                        nodes.insert(node);
                    }
                    Ok(declaring)
                });
            let resolve_in_file = match declaring_file {
                Some(Err(())) => return true,
                Some(Ok(declaring)) => db.lookup_file(declaring).unwrap_or(file),
                None => file,
            };
            if let Some(ty) = vlie_declarations_kotlin::aliased_type(db, own, *loc)
                && let Some(expanded) = vlie_name_resolution::resolve_type_ref_to_id(
                    db,
                    &vlie_name_resolution::file_import_map(db, resolve_in_file),
                    &ty,
                )
            {
                seen.insert(expanded);
            }
        } else if let Some(owner) = vlie_analysis_symbols::symbol::owner_of(symbol) {
            seen.insert(owner);
        }
    }
    let mut queue: Vec<TypeId<'_>> = seen.iter().copied().collect();
    while let Some(class) = queue.pop() {
        db.unwind_if_revision_cancelled();
        if let DeclOrigin::Source(declaring)
        | DeclOrigin::Anonymous {
            file: declaring, ..
        }
        | DeclOrigin::Local {
            file: declaring, ..
        } = class.origin_ref(db)
            && *declaring != own
        {
            let Some(&node) = graph.files.get(declaring) else {
                return true;
            };
            nodes.insert(node);
        }
        queue.extend(
            vlie_inference_bodies::direct_supertypes(db, view, class)
                .into_iter()
                .filter(|&supertype| seen.insert(supertype)),
        );
    }
    let names = spelled_names(db, file);
    let starts = graph.roots(&names, file.language(db).is_kotlin());
    !graph
        .closures
        .reaches_all(starts, nodes, &graph.implicit_reach)
}

/// Every class in the types inference gave the expressions and locals of
/// `file`'s bodies, type arguments and bounds included.
fn met_classes<'db>(db: &'db dyn Db, file: SourceFile) -> FxHashSet<TypeId<'db>> {
    let mut seen: FxHashSet<Type<'db>> = FxHashSet::default();
    let mut queue: Vec<Type<'db>> = Vec::new();
    for body in vlie_analysis_symbols::navigation::file_bodies(db, file) {
        let inference = vlie_inference_bodies::inference(db, body);
        let types = inference.expr_types.values();
        queue.extend(
            types
                .chain(inference.binding_types.values().copied())
                .filter(|&ty| seen.insert(ty)),
        );
    }
    let mut classes = FxHashSet::default();
    while let Some(ty) = queue.pop() {
        let mut parts: Vec<Type<'db>> = Vec::new();
        match ty.kind(db) {
            TypeKind::Applied { base, args, outer } => {
                classes.insert(*base);
                parts.extend(args.iter().filter_map(|arg| arg.inner()));
                parts.extend(outer);
            }
            TypeKind::Array(element) => parts.push(*element),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                parts.extend(receiver);
                parts.extend(params);
                parts.push(*ret);
            }
            TypeKind::Intersection(types) => parts.extend(types),
            TypeKind::Flexible { lower, upper } => parts.extend([*lower, *upper]),
            captured @ TypeKind::Captured { .. } => parts.extend(captured.capture_bounds()),
            TypeKind::Error
            | TypeKind::Never
            | TypeKind::Unit
            | TypeKind::Primitive(_)
            | TypeKind::IntegerLiteral(_)
            | TypeKind::TypeParam { .. }
            | TypeKind::InferVar { .. } => {}
        }
        queue.extend(parts.into_iter().filter(|&part| seen.insert(part)));
    }
    classes
}
