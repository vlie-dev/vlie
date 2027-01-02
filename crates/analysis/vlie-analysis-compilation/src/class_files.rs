// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The warnings and errors javac's `ClassReader` gives while it reads the
//! class files a compilation completes, which javac reports once per class
//! file and with no source position (ADR-0581).
//!
//! [`class_files_completed`] gives, per file, the class-file types the
//! file's analysis completes; [`class_file_diagnostics`] unions them per
//! compilation and reports each class's notes. Like `werror_diagnostic`, the
//! union needs every file of a compilation, so only a caller that analyzed
//! the whole compilation, `vlie check`, runs it, and the language server
//! doesn't.

use std::hash::Hash;
use std::sync::Arc;
use std::time::Duration;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::Diagnostic;
use vlie_hir_queries::DefKind;
use vlie_item_tree::{
    Annotation, ClassItem, ImportItem, Item, MemberItem, Name, ParamItem, TypeParam, TypeRef,
};
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};
use vlie_type_model::{Type, TypeArg, TypeKind};

use crate::compilation::CompilationDiagnostic;

/// What one unit produced, and what it cost.
#[derive(Clone)]
pub struct UnitReport {
    /// The file these diagnostics belong to.
    pub unit: SourceFile,
    /// Its composed diagnostics. Display severity resolution is the caller's job.
    pub diagnostics: Arc<[Diagnostic]>,
    /// A panic interrupted some of the unit's diagnostic work.
    pub partial: bool,
    /// Per-file availability was reduced by a parse cap.
    pub capped: bool,
    /// Wall time for this unit alone.
    ///
    /// Salsa memoizes across units, so a shared dependency's cost lands on
    /// whichever unit forced it first. This is what the unit *cost to run here*,
    /// not what it would cost in isolation.
    pub elapsed: Duration,
}

mod accumulator;
mod findings;
mod source_notes;

pub use accumulator::CompletedClassFiles;
pub use source_notes::source_class_notes;

/// The class-file types the analysis of `file` completes, each closed over
/// its supertypes and enclosing classes, as javac completes these with the
/// class: the types the file's declarations and imports name, and the types,
/// members' owners and constructors' classes inference recorded for its
/// bodies. A class javac completes only through a type inference didn't
/// record is missed.
#[salsa::tracked(returns(clone), lru = 128)]
pub fn class_files_completed<'db>(db: &'db dyn Db, file: SourceFile) -> Arc<[TypeId<'db>]> {
    if file.language(db) != Language::Java {
        return Arc::from([]);
    }
    let mut found: FxHashSet<TypeId<'db>> = FxHashSet::default();
    declared_types(db, file, &mut found);
    let bodies: Vec<_> = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .chain(vlie_hir_queries::file_field_initializers(db, file))
        .map(|func| vlie_inference_bodies::inference(db, func))
        .collect();
    // An interned type has the same outgoing edges in every body of this
    // file, so one walk over them all expands each type once.
    let types = bodies.iter().flat_map(|body| body.expr_types.values());
    reachable(types, |ty: Type<'db>, next| {
        type_successors(db, ty, &mut found, next);
    });
    let defs = bodies.iter().flat_map(|body| {
        body.call_resolutions
            .values()
            .chain(body.path_resolutions.values())
            .chain(body.field_resolutions.values())
            .chain(body.constructor_resolutions().iter().map(|(_, d)| d))
    });
    found.extend(defs.filter_map(|def| match &def.kind {
        DefKind::Type(tid) => Some(*tid),
        DefKind::Function(member)
        | DefKind::Field(member)
        | DefKind::Property(member)
        | DefKind::Constructor(member) => Some(member.owner),
        _ => None,
    }));
    // The supertypes and the enclosing class of each class file, which javac
    // completes with it (`ClassFinder.completeEnclosing`), as the file's
    // compilation reads them (ADR-0620), and the annotation interfaces its
    // annotations give an element value, which javac completes to find the
    // element (ADR-0695).
    let from = file.file_id(db);
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    let found = reachable(found, |tid, next| {
        if !is_class_file(db, file, tid) {
            return;
        }
        next.extend(vlie_inference_bodies::direct_supertypes(db, view, tid));
        next.extend(vlie_declaration_index::enclosing_class_type_id_in(
            db, view, tid,
        ));
        let annotation_types = class_file_notes(db, from, tid)
            .map(|notes| notes.annotation_types)
            .unwrap_or_default();
        next.extend(
            annotation_types
                .iter()
                .filter_map(|binary| type_of_binary_name(db, from, binary)),
        );
    });
    let mut classes: Vec<TypeId<'db>> = found
        .into_iter()
        .filter(|t| is_class_file(db, file, *t))
        .collect();
    classes.sort_by_cached_key(|t| binary_name(db, *t));
    Arc::from(classes)
}

/// The nodes of a graph that `roots` reach, the roots included.
///
/// `expand` is asked about each node once, however many roots and other
/// nodes lead to it, and adds the nodes it leads to to the list.
pub fn reachable<T: Copy + Eq + Hash>(
    roots: impl IntoIterator<Item = T>,
    mut expand: impl FnMut(T, &mut Vec<T>),
) -> FxHashSet<T> {
    let mut reached = FxHashSet::default();
    let mut pending = Vec::new();
    for root in roots {
        pending.push(root);
        while let Some(node) = pending.pop() {
            if reached.insert(node) {
                expand(node, &mut pending);
            }
        }
    }
    reached
}

/// Whether the compilation of `file`, a Java file, reads `tid` from a class
/// file: a library class, a Java source class another compilation compiles,
/// another build module's or the main one's for a test file, whose output
/// javac reads, and any Kotlin source class, which kotlinc compiles before
/// javac reads its output (ADR-0695).
fn is_class_file(db: &dyn Db, file: SourceFile, tid: TypeId<'_>) -> bool {
    match tid.origin(db) {
        DeclOrigin::Bytecode => true,
        DeclOrigin::Source(declaring) => {
            db.lookup_file(declaring)
                .is_some_and(|source| match source.language(db) {
                    Language::Java => {
                        compilation_key(db, declaring) != compilation_key(db, file.file_id(db))
                    }
                    Language::Kotlin => true,
                    _ => false,
                })
        }
        _ => false,
    }
}

/// A build module and the name of one of its compilations, such as `main` or
/// `test`, each `None` where the project model names none.
type CompilationKey = (Option<SmolStr>, Option<SmolStr>);

/// The build module and the compilation that compile `file`.
fn compilation_key(db: &dyn Db, file: vlie_salsa::FileId) -> CompilationKey {
    let module = db.module_assignments().and_then(|a| a.module_of(db, file));
    let compilation = db
        .file_compilations()
        .and_then(|c| c.compilation_of(db, file))
        .map(|c| c.name);
    (module, compilation)
}

/// What javac notes as it reads the class file of `tid` in the compilation
/// of `from`: a library class's notes from its stub, and a source class's
/// from what its class file holds (`source_class_notes`).
fn class_file_notes(
    db: &dyn Db,
    from: vlie_salsa::FileId,
    tid: TypeId<'_>,
) -> Option<vlie_binary_declarations::ReadNotes> {
    match tid.origin(db) {
        DeclOrigin::Bytecode => {
            vlie_declaration_index::type_decl_from(db, from, tid).read_notes(db)
        }
        DeclOrigin::Source(declaring) => {
            let source = db.lookup_file(declaring)?;
            let class_path = tid.fqn(db).class_path;
            source_class_notes(db, source)
                .iter()
                .find(|(path, _)| *path == class_path)
                .map(|(_, notes)| notes.clone())
        }
        _ => None,
    }
}

/// The class of the binary name `binary`, `a.Outer$Mode`, as the
/// compilation of `from` finds it, or `None` when it finds none.
fn type_of_binary_name<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::FileId,
    binary: &str,
) -> Option<TypeId<'db>> {
    let (package, classes) = binary.rsplit_once('.').unwrap_or(("", binary));
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    // A `$` separates a class from its member class, and is also a letter of
    // an identifier, so each one may end a class's name. The classes that
    // exist for the first names of `rest`, each with what follows its name,
    // are in the order to try them from the back.
    let classes_of = |outer: Option<TypeId<'db>>, rest: &'_ str| {
        let ends = rest.match_indices('$').map(|(at, _)| at);
        let mut found: Vec<_> = ends
            .chain([rest.len()])
            .filter_map(|end| {
                let name = &rest[..end];
                let class = match outer {
                    None => vlie_declaration_index::resolve_type_id_from(db, from, package, name),
                    Some(outer) => {
                        vlie_declaration_index::declared_nested_type_id_in(db, view, outer, name)
                    }
                };
                Some((class?, (end < rest.len()).then(|| end + 1)))
            })
            .collect();
        found.reverse();
        found
    };
    let mut pending: Vec<(TypeId<'db>, Option<&str>)> = Vec::new();
    let mut outer = None;
    let mut rest = classes;
    loop {
        pending.extend(
            classes_of(outer, rest)
                .into_iter()
                .map(|(class, next)| (class, next.map(|at| &rest[at..]))),
        );
        match pending.pop()? {
            (class, None) => return Some(class),
            (class, Some(members)) => (outer, rest) = (Some(class), members),
        }
    }
}

/// Adds the types the declarations and imports of `file` name.
fn declared_types<'db>(db: &'db dyn Db, file: SourceFile, found: &mut FxHashSet<TypeId<'db>>) {
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let file_id = file.file_id(db);
    let fim = vlie_name_resolution::file_import_map(db, file);
    // javac's `TypeEnter` attributes the qualifier of every import, so a
    // type-import-on-demand completes the class it names, while a package's
    // on-demand import completes none of its classes.
    let qualifiers = tree.imports.iter().filter_map(|import| match import {
        ImportItem::Named { path, .. }
        | ImportItem::StaticNamed { path, .. }
        | ImportItem::StaticStar { path, .. }
        | ImportItem::Star { path, .. } => path.split_last(),
        ImportItem::Module { .. } => None,
    });
    for (name, qualifier) in qualifiers {
        let type_ref = TypeRef::named(qualifier, name.clone());
        if let Some(tid) = vlie_name_resolution::resolve_type_ref_to_id(db, &fim, &type_ref) {
            found.insert(tid);
        }
    }
    let mut classes: Vec<(vlie_declaration_types::ItemLoc, &ClassItem)> = tree
        .items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| match item {
            Item::Class(class) => Some((
                vlie_declaration_types::ItemLoc::top_level(i as u32),
                &**class,
            )),
            _ => None,
        })
        .collect();
    while let Some((loc, class)) = classes.pop() {
        let fqn = vlie_declaration_index::compute_fqn(file_id, tree, &loc);
        let owner = TypeId::new(db, DeclOrigin::Source(file_id), fqn);
        let mut names = WrittenTypes {
            db,
            owner,
            annotations: FxHashSet::default(),
            found,
        };
        names.annotations(&class.annotations);
        names.types(&class.superclass, &[]);
        names.types(&class.interfaces, &[]);
        names.type_params(&class.type_params);
        for (index, member) in class.members.iter().enumerate() {
            match member {
                MemberItem::Field(f) => {
                    names.annotations(&f.annotations);
                    names.types([&f.type_ref], &[]);
                }
                MemberItem::Method(m) => {
                    names.annotations(&m.annotations);
                    names.type_params(&m.type_params);
                    names.types(&m.return_type, &m.type_params);
                    names.params(&m.params, &m.type_params);
                    names.types(&m.throws, &m.type_params);
                }
                MemberItem::Constructor(c) => {
                    names.annotations(&c.annotations);
                    names.type_params(&c.type_params);
                    names.params(&c.params, &c.type_params);
                    names.types(&c.throws, &c.type_params);
                }
                MemberItem::EnumConstant(c) => names.annotations(&c.annotations),
                MemberItem::Nested(inner) => {
                    classes.push((loc.clone().nested(index as u32), inner));
                }
                MemberItem::Property(_) | MemberItem::Initializer(_) | MemberItem::TypeAlias(_) => {
                }
            }
        }
    }
}

/// Collects the classes that the types and annotations written in the
/// declaration of `owner` name.
struct WrittenTypes<'a, 'db> {
    db: &'db dyn Db,
    owner: TypeId<'db>,
    /// The annotation names already resolved, as `owner` writes the same
    /// few on many members.
    annotations: FxHashSet<(&'a [Name], &'a Name)>,
    found: &'a mut FxHashSet<TypeId<'db>>,
}

impl<'a> WrittenTypes<'a, '_> {
    /// Adds the interface of each of `annotations`, which javac completes
    /// as it attributes the annotation.
    fn annotations(&mut self, annotations: &'a [Annotation]) {
        for annotation in annotations {
            let qualifier = annotation.qualifier.as_deref().unwrap_or_default();
            if self.annotations.insert((qualifier, &annotation.name)) {
                self.class(&TypeRef::named(qualifier, annotation.name.clone()));
            }
        }
    }

    /// Adds the bounds of the type parameters `declared`.
    fn type_params(&mut self, declared: &'a [TypeParam]) {
        for param in declared {
            self.annotations(&param.annotations);
            self.types(&param.bounds, declared);
        }
    }

    fn params(&mut self, params: &'a [ParamItem], shadowing: &[TypeParam]) {
        for param in params {
            self.annotations(&param.annotations);
            self.types([&param.type_ref], shadowing);
        }
    }

    /// Adds the classes `types` name, with their type arguments and the
    /// annotations on them. A name one of `shadowing`, the type parameters
    /// of the method that writes the types, declares is no class (JLS 6.4.1).
    fn types(&mut self, types: impl IntoIterator<Item = &'a TypeRef>, shadowing: &[TypeParam]) {
        let mut pending: Vec<&TypeRef> = types.into_iter().collect();
        while let Some(current) = pending.pop() {
            match current {
                TypeRef::Named {
                    qualifier,
                    name,
                    type_args,
                    qualifier_args,
                    ..
                } => {
                    let shadowed =
                        qualifier.is_empty() && shadowing.iter().any(|param| param.name == *name);
                    if !shadowed {
                        self.class(current);
                    }
                    pending.extend(type_args);
                    pending.extend(qualifier_args.iter().flatten());
                }
                TypeRef::Annotated {
                    annotations, inner, ..
                } => {
                    self.annotations(annotations);
                    pending.push(inner);
                }
                TypeRef::Array { element, .. } => pending.push(element),
                TypeRef::Wildcard {
                    bound: Some((_, bound)),
                } => pending.push(bound),
                TypeRef::Intersection(parts) => pending.extend(parts),
                _ => {}
            }
        }
    }

    fn class(&mut self, name: &TypeRef) {
        self.found
            .extend(vlie_name_resolution::resolve_type_ref_in_class(
                self.db, self.owner, name,
            ));
    }
}

/// Adds the class `ty` names to `found`, and the types `ty` is made of, such
/// as its type arguments, to `next`.
fn type_successors<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
    found: &mut FxHashSet<TypeId<'db>>,
    next: &mut Vec<Type<'db>>,
) {
    match ty.kind(db) {
        TypeKind::Applied { base, args, outer } => {
            found.insert(*base);
            next.extend(args.iter().filter_map(TypeArg::inner));
            next.extend(*outer);
        }
        TypeKind::Array(element) => next.push(*element),
        TypeKind::Intersection(parts) => next.extend(parts.iter().copied()),
        _ => {}
    }
}

/// The binary name `tid` has in a class file, `java.util.Map$Entry`, which
/// orders a compilation's class files.
pub fn binary_name(db: &dyn Db, tid: TypeId<'_>) -> String {
    let fqn = tid.fqn(db);
    let classes = fqn.class_path.join("$");
    if fqn.package.is_empty() {
        classes
    } else {
        format!("{}.{classes}", fqn.package)
    }
}

/// Keep the class-file queries' memos of at most `cap` files.
pub fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    class_files_completed::set_lru_capacity(db, cap);
    source_notes::set_memo_capacity(db, cap);
}

/// The diagnostics javac's `ClassReader` gives across the workspace's Java
/// compilations: `big.major.version` for a class file one version past the
/// compiling JDK's own, `classfile.future.attribute` for an attribute above
/// the class file's own version, `invalid.utf8.in.classfile` for a malformed
/// string javac reads leniently below source level 22, and
/// `preview.feature.disabled.classfile` or `preview.feature.use.classfile`
/// for a class file that uses preview features, by whether the compilation
/// enables them.
pub fn class_file_diagnostics(db: &dyn Db) -> Arc<[CompilationDiagnostic]> {
    let Some(workspace) = db.workspace() else {
        return Arc::from([]);
    };
    let mut completed = CompletedClassFiles::new();
    for &file in workspace.files(db).iter() {
        let Some(source) = db.lookup_file(file) else {
            continue;
        };
        completed.record_file(db, source);
    }
    completed.into_diagnostics(db).into()
}
