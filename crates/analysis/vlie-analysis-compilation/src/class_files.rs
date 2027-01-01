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

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_item_tree::{ClassItem, ImportItem, Item, MemberItem, TypeRef};
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_hir_queries::DefKind;
use vlie_salsa::{CheckedFiles, Db, DeclOrigin, SourceFile, TypeId};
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

mod source_notes;

pub use source_notes::source_class_notes;

/// The class-file types the analysis of `file` completes, each closed over
/// its supertypes, as javac completes a class's supertypes with the class:
/// the types the file's declarations and imports name, and the types,
/// members' owners and constructors' classes inference recorded for its
/// bodies. A class javac completes only through a type inference didn't
/// record is missed.
#[salsa::tracked(returns(clone), lru = 128)]
pub fn class_files_completed<'db>(db: &'db dyn Db, file: SourceFile) -> Arc<[TypeId<'db>]> {
    let mut found: FxHashSet<TypeId<'db>> = FxHashSet::default();
    if file.language(db) != Language::Java {
        return Arc::from([]);
    }
    declared_types(db, file, &mut found);
    // An interned type has the same outgoing edges in every body of
    // this file. Traverse each type once, including shared arguments.
    let mut visited = FxHashSet::default();
    let functions = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .chain(vlie_hir_queries::file_field_initializers(db, file));
    for func in functions {
        let inference = vlie_inference_bodies::inference(db, func);
        for ty in inference.expr_types.values() {
            type_classes(db, ty, &mut found, &mut visited);
        }
        let defs = inference
            .call_resolutions
            .values()
            .chain(inference.path_resolutions.values())
            .chain(inference.field_resolutions.values())
            .chain(inference.constructor_resolutions().iter().map(|(_, d)| d));
        for def in defs {
            match &def.kind {
                DefKind::Type(tid) => {
                    found.insert(*tid);
                }
                DefKind::Function(member)
                | DefKind::Field(member)
                | DefKind::Property(member)
                | DefKind::Constructor(member) => {
                    found.insert(member.owner);
                }
                _ => {}
            }
        }
    }
    // The supertypes of each class file, which javac completes with it, as
    // the file's compilation reads them (ADR-0620), and the annotation
    // interfaces its annotations give an element value, which javac
    // completes to find the element (ADR-0695).
    let from = file.file_id(db);
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    let mut stack: Vec<TypeId<'db>> = found.iter().copied().collect();
    while let Some(tid) = stack.pop() {
        if !is_class_file(db, file, tid) {
            continue;
        }
        let annotation_types = class_file_notes(db, from, tid)
            .map(|notes| notes.annotation_types)
            .unwrap_or_default();
        let completed = vlie_inference_bodies::direct_supertypes(db, view, tid)
            .into_iter()
            .chain(
                annotation_types
                    .iter()
                    .filter_map(|binary| type_of_binary_name(db, from, binary)),
            );
        for next in completed {
            if found.insert(next) {
                stack.push(next);
            }
        }
    }
    let mut classes: Vec<TypeId<'db>> = found
        .into_iter()
        .filter(|t| is_class_file(db, file, *t))
        .collect();
    classes.sort_by_cached_key(|t| binary_name(db, *t));
    Arc::from(classes)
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

/// The build module and the compilation, such as `main` or `test`, that
/// compile `file`.
fn compilation_key(db: &dyn Db, file: vlie_salsa::FileId) -> (Option<SmolStr>, Option<SmolStr>) {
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
        DeclOrigin::Bytecode => vlie_declaration_index::type_decl_from(db, from, tid).read_notes(db),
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
    let mut names = classes.split('$');
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    let top = vlie_declaration_index::resolve_type_id_from(db, from, package, names.next()?)?;
    names.try_fold(top, |outer, name| {
        vlie_declaration_index::declared_nested_type_id_in(db, view, outer, name)
    })
}

/// Adds the types the declarations and imports of `file` name.
fn declared_types<'db>(db: &'db dyn Db, file: SourceFile, found: &mut FxHashSet<TypeId<'db>>) {
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let file_id = file.file_id(db);
    let fim = vlie_name_resolution::file_import_map(db, file);
    // javac's `TypeEnter` attributes the qualifier of every import, so a
    // type-import-on-demand completes the class it names, while a package's
    // on-demand import completes none of its classes.
    for import in tree.imports.iter() {
        let path = match import {
            ImportItem::Named { path, .. }
            | ImportItem::StaticNamed { path, .. }
            | ImportItem::StaticStar { path, .. }
            | ImportItem::Star { path, .. } => &path[..],
            ImportItem::Module { .. } => continue,
        };
        let Some((name, qualifier)) = path.split_last() else {
            continue;
        };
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
            Item::Class(class) => Some((vlie_declaration_types::ItemLoc::top_level(i as u32), &**class)),
            _ => None,
        })
        .collect();
    while let Some((loc, class)) = classes.pop() {
        let fqn = vlie_declaration_index::compute_fqn(file_id, tree, &loc);
        let owner = TypeId::new(db, DeclOrigin::Source(file_id), fqn);
        let mut refs: Vec<&TypeRef> = class
            .superclass
            .iter()
            .chain(class.interfaces.iter())
            .collect();
        for (index, member) in class.members.iter().enumerate() {
            match member {
                MemberItem::Field(f) => refs.push(&f.type_ref),
                MemberItem::Method(m) => {
                    refs.extend(m.return_type.iter());
                    refs.extend(m.params.iter().map(|p| &p.type_ref));
                    refs.extend(m.throws.iter());
                }
                MemberItem::Constructor(c) => {
                    refs.extend(c.params.iter().map(|p| &p.type_ref));
                    refs.extend(c.throws.iter());
                }
                MemberItem::Nested(inner) => {
                    classes.push((loc.clone().nested(index as u32), inner));
                }
                _ => {}
            }
        }
        for type_ref in refs {
            type_ref_classes(db, owner, type_ref, found);
        }
    }
}

/// Adds the classes `type_ref`, written in `owner`, names, its type
/// arguments' included.
fn type_ref_classes<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    type_ref: &TypeRef,
    found: &mut FxHashSet<TypeId<'db>>,
) {
    let mut stack = vec![type_ref];
    while let Some(current) = stack.pop() {
        match current.unannotated() {
            TypeRef::Named { type_args, .. } => {
                if let Some(tid) = vlie_name_resolution::resolve_type_ref_in_class(db, owner, current) {
                    found.insert(tid);
                }
                stack.extend(type_args.iter());
            }
            TypeRef::Annotated { inner: element, .. }
            | TypeRef::DefinitelyNonNull(element)
            | TypeRef::Array { element, .. } => stack.push(element),
            TypeRef::Wildcard {
                bound: Some((_, bound)),
            } => stack.push(bound),
            TypeRef::Intersection(parts) => stack.extend(parts.iter()),
            _ => {}
        }
    }
}

#[cfg(test)]
thread_local! {
    static EXPANDED_TYPES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Adds the classes `ty` names, its type arguments' included.
fn type_classes<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
    found: &mut FxHashSet<TypeId<'db>>,
    visited: &mut FxHashSet<Type<'db>>,
) {
    let mut stack = Vec::new();
    let mut next = Some(ty);
    while let Some(current) = next.take().or_else(|| stack.pop()) {
        if !visited.insert(current) {
            continue;
        }
        #[cfg(test)]
        EXPANDED_TYPES.set(EXPANDED_TYPES.get() + 1);
        match current.kind(db) {
            TypeKind::Applied { base, args, outer } => {
                found.insert(*base);
                for arg in args.iter() {
                    if let TypeArg::Invariant(t)
                    | TypeArg::Covariant(t)
                    | TypeArg::Contravariant(t) = arg
                    {
                        stack.push(*t);
                    }
                }
                if let Some(outer) = outer {
                    stack.push(*outer);
                }
            }
            TypeKind::Array(element) => stack.push(*element),
            TypeKind::Intersection(parts) => stack.extend(parts.iter().copied()),
            _ => {}
        }
    }
}

/// `tid`'s binary name, `java.util.Map$Entry`, which orders a compilation's
/// class files.
/// The binary name `tid` has in a class file.
pub fn binary_name(db: &dyn Db, tid: TypeId<'_>) -> String {
    let fqn = tid.fqn(db);
    let classes = fqn.class_path.join("$");
    if fqn.package.is_empty() {
        classes
    } else {
        format!("{}.{classes}", fqn.package)
    }
}

/// Size the class-file diagnostic queries' LRU caps for `cap` entries.
/// Size the class-file completion memo capacity to `cap`.
pub fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    class_files_completed::set_lru_capacity(db, cap);
    source_notes::set_memo_capacity(db, cap);
}

type CompilationKey = (Option<SmolStr>, Option<SmolStr>);

/// The class files one compilation completes, by the file that completes
/// them.
#[derive(Clone)]
struct CompilationClasses {
    /// The file whose target versions and enabled checks the compilation's
    /// diagnostics follow: the lowest [`vlie_salsa::FileId`] recorded for
    /// this compilation.
    sample: vlie_salsa::FileId,
    by_file: FxHashMap<vlie_salsa::FileId, Vec<(DeclOrigin, vlie_salsa::FqName)>>,
}

/// Owned accumulator of class files completed per compilation across analysis
/// waves, so batch callers can collect [`class_files_completed`] while each
/// wave's AST/HIR caches are hot and still call `db.gc_sweep()` between waves
/// without holding database-borrowed [`TypeId`] handles.
///
/// It keeps each file's class files apart, so a caller that analyzes files
/// again, as `vlie check --watch` does after each change, records only the
/// files it analyzed, forgets the removed ones, and still evaluates every
/// compilation over all of its files.
#[derive(Clone, Default)]
pub struct CompletedClassFiles {
    compilations: BTreeMap<CompilationKey, CompilationClasses>,
    key_of: FxHashMap<vlie_salsa::FileId, CompilationKey>,
}

impl CompletedClassFiles {
    /// Create an empty accumulator.
    pub fn new() -> Self {
        Self::default()
    }

    /// Record the class files completed by `file` into its compilation's
    /// set, replacing what an earlier record of the same file held.
    ///
    /// A record of a file already recorded in the same compilation replaces
    /// its entry in place, so refreshing every file of a compilation costs
    /// one record each.
    pub fn record_file(&mut self, db: &dyn Db, file: SourceFile) {
        let file_id = file.file_id(db);
        if file.language(db) != Language::Java
            || vlie_analysis_symbols::file_availability(db, file, vlie_salsa::AvailabilityLevel::FullSemantic)
                < vlie_salsa::AvailabilityLevel::FullSemantic
        {
            self.forget_file(file_id);
            return;
        }
        let key = compilation_key(db, file_id);
        if self.key_of.get(&file_id).is_some_and(|old| *old != key) {
            self.forget_file(file_id);
        }
        let classes = class_files_completed(db, file)
            .iter()
            .map(|&tid| (tid.origin(db), tid.fqn(db)))
            .collect();
        self.key_of.insert(file_id, key.clone());
        let entry = self
            .compilations
            .entry(key)
            .or_insert_with(|| CompilationClasses {
                sample: file_id,
                by_file: FxHashMap::default(),
            });
        entry.sample = entry.sample.min(file_id);
        entry.by_file.insert(file_id, classes);
    }

    /// Record a complete, uncapped driver report, forgetting any stale record otherwise.
    pub fn record_report(&mut self, db: &dyn Db, report: &UnitReport) {
        if report.partial || report.capped {
            self.forget_file(report.unit.file_id(db));
        } else {
            self.record_file(db, report.unit);
        }
    }

    /// Drop what `file` was recorded with, as for a file deleted from the
    /// workspace. A compilation that loses its sample file takes its lowest
    /// remaining file as the sample, and one that loses its last file is
    /// gone.
    pub fn forget_file(&mut self, file: vlie_salsa::FileId) {
        let Some(key) = self.key_of.remove(&file) else {
            return;
        };
        let Some(entry) = self.compilations.get_mut(&key) else {
            return;
        };
        entry.by_file.remove(&file);
        if entry.by_file.is_empty() {
            self.compilations.remove(&key);
        } else if entry.sample == file
            && let Some(&first) = entry.by_file.keys().min()
        {
            entry.sample = first;
        }
    }

    /// Drop every recorded file and compilation.
    pub fn clear(&mut self) {
        self.compilations.clear();
        self.key_of.clear();
    }

    /// Merge every file recorded in `other` into `self`, replacing any prior
    /// entry for the same file without touching Salsa.
    pub fn merge(&mut self, other: Self) {
        for (key, entry) in other.compilations {
            let sample = entry.sample;
            for (file_id, classes) in entry.by_file {
                if self.key_of.get(&file_id).is_some_and(|old| *old != key) {
                    self.forget_file(file_id);
                }
                self.key_of.insert(file_id, key.clone());
                let dest =
                    self.compilations
                        .entry(key.clone())
                        .or_insert_with(|| CompilationClasses {
                            sample,
                            by_file: FxHashMap::default(),
                        });
                dest.sample = dest.sample.min(sample);
                dest.by_file.insert(file_id, classes);
            }
        }
    }

    /// Return a new accumulator holding only the recorded entries for `files`,
    /// without running any Salsa query.
    #[must_use]
    pub fn subset(&self, files: &[vlie_salsa::FileId]) -> Self {
        let mut out = Self::new();
        for &file_id in files {
            let Some(key) = self.key_of.get(&file_id) else {
                continue;
            };
            let Some(classes) = self
                .compilations
                .get(key)
                .and_then(|entry| entry.by_file.get(&file_id))
            else {
                continue;
            };
            out.key_of.insert(file_id, key.clone());
            let dest = out
                .compilations
                .entry(key.clone())
                .or_insert_with(|| CompilationClasses {
                    sample: file_id,
                    by_file: FxHashMap::default(),
                });
            dest.sample = dest.sample.min(file_id);
            dest.by_file.insert(file_id, classes.clone());
        }
        out
    }

    /// Evaluate the per-compilation class-file diagnostics for all recorded
    /// compilations.
    pub fn diagnostics(&self, db: &dyn Db) -> Vec<CompilationDiagnostic> {
        let mut out = Vec::new();
        for entry in self.compilations.values() {
            let classes: FxHashSet<&(DeclOrigin, vlie_salsa::FqName)> =
                entry.by_file.values().flatten().collect();
            let classes: Vec<TypeId<'_>> = classes
                .into_iter()
                .map(|(origin, fqn)| TypeId::new(db, origin.clone(), fqn.clone()))
                .collect();
            let from = entry.sample;
            let module = crate::options_module(db, from);
            let versions = vlie_salsa::resolve_target_versions(db, from);
            let levels = ClassFileLevels::of(db, from, entry.by_file.keys().copied(), &versions);
            collect_compilation_class_file_diagnostics(
                db, &module, from, &versions, &levels, classes, &mut out,
            );
        }
        out
    }

    /// Evaluate the per-compilation class-file diagnostics for all recorded
    /// compilations, consuming the accumulator.
    pub fn into_diagnostics(self, db: &dyn Db) -> Vec<CompilationDiagnostic> {
        self.diagnostics(db)
    }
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

/// The codes of the checks that read class files.
const CLASS_FILE_KINDS: &[DiagnosticKind] = &[
    DiagnosticKind::ClassFileBigMajorVersion,
    DiagnosticKind::ClassFileFutureAttribute,
    DiagnosticKind::ClassFileInvalidUtf8,
    DiagnosticKind::PreviewClassFileDisabled,
    DiagnosticKind::PreviewClassFileUse,
    DiagnosticKind::UnknownEnumConstantReason,
    DiagnosticKind::UnknownEnumConstant,
];

/// The class-file checks that run for one compilation, each with the level
/// its findings are reported at.
struct ClassFileLevels(Vec<(DiagnosticKind, Severity)>);

impl ClassFileLevels {
    /// The levels in the compilation of `from`, or, where the project model
    /// names none, in `files`, the files that complete its class files. A
    /// class file has no source file, so whether the build generates a file
    /// decides nothing.
    fn of(
        db: &dyn Db,
        from: vlie_salsa::FileId,
        files: impl Iterator<Item = vlie_salsa::FileId>,
        versions: &vlie_core::TargetVersions,
    ) -> Self {
        let javac = vlie_salsa::javac_options_of(db, from);
        let compilation = db
            .file_compilations()
            .and_then(|compilations| compilations.compilation_of(db, from));
        let mut listed: Vec<vlie_salsa::FileId> = Vec::new();
        let files = match &compilation {
            Some(id) => CheckedFiles::Compilations(std::slice::from_ref(id)),
            None => {
                listed.extend(files);
                listed.sort_unstable();
                CheckedFiles::Files(&listed)
            }
        };
        let level = |&kind| {
            vlie_salsa::compilation_level(db, files, kind, &javac, versions).map(|l| (kind, l))
        };
        Self(CLASS_FILE_KINDS.iter().filter_map(level).collect())
    }

    fn get(&self, kind: DiagnosticKind) -> Option<Severity> {
        self.0
            .iter()
            .find(|(on, _)| *on == kind)
            .map(|&(_, level)| level)
    }
}

fn collect_compilation_class_file_diagnostics<'db>(
    db: &'db dyn Db,
    module: &Option<SmolStr>,
    from: vlie_salsa::FileId,
    versions: &vlie_core::TargetVersions,
    levels: &ClassFileLevels,
    mut classes: Vec<TypeId<'db>>,
    out: &mut Vec<CompilationDiagnostic>,
) {
    // Each code that is on is checked once per compilation, over every
    // class file it reads.
    for &(kind, _) in &levels.0 {
        vlie_runtime::counters::record_check(kind);
    }
    // One look at an annotation's constants serves both enum codes, since
    // which of them a constant gets follows from the ones before it, so it is
    // skipped only where both are off.
    let reads_enums = [
        DiagnosticKind::UnknownEnumConstantReason,
        DiagnosticKind::UnknownEnumConstant,
    ]
    .into_iter()
    .any(|kind| levels.get(kind).is_some());
    classes.sort_by_cached_key(|t| binary_name(db, *t));
    // The enum classes the compilation has failed to find, which javac
    // marks missing on the first failure.
    let mut missing: FxHashSet<SmolStr> = FxHashSet::default();
    for tid in classes {
        let mut found = read_notes_diagnostics(db, from, tid, versions);
        if reads_enums {
            found.extend(enum_constant_diagnostics(
                db,
                from,
                tid,
                versions,
                &mut missing,
            ));
        }
        for diagnostic in found {
            out.extend(
                levels
                    .get(diagnostic.kind)
                    .map(|severity| CompilationDiagnostic {
                        module: module.clone(),
                        lint: diagnostic.kind.javac_lint_at(versions.java_compiler),
                        diagnostic,
                        severity,
                    }),
            );
        }
    }
}

/// The diagnostics javac gives while it reads the class file of `tid` in a
/// compilation at `versions`: the copy the compilation of its file `from`
/// reads (ADR-0571).
fn read_notes_diagnostics(
    db: &dyn Db,
    from: vlie_salsa::FileId,
    tid: TypeId<'_>,
    versions: &vlie_core::TargetVersions,
) -> Vec<Diagnostic> {
    let decl = vlie_declaration_index::type_decl_from(db, from, tid);
    let Some(notes) = decl.read_notes(db) else {
        return Vec::new();
    };
    // A class file javac rejects reports `cant.access` at its uses instead.
    if decl.rejected_at(db, versions).is_some() {
        return Vec::new();
    }
    let name = SmolStr::new(binary_name(db, tid));
    let mut out = Vec::new();
    let mut push = |kind: DiagnosticKind, args: Vec<SmolStr>| {
        out.push(Diagnostic::of_compilation(kind, args));
    };
    // The compiling JDK's javac reads one major version past its own with
    // a warning (REQ-9473).
    let max_major = versions.max_class_major();
    if max_major.checked_add(1) == Some(notes.major) && !notes.is_preview() {
        push(
            DiagnosticKind::ClassFileBigMajorVersion,
            vec![
                name.clone(),
                SmolStr::new(notes.major.to_string()),
                SmolStr::new(max_major.to_string()),
            ],
        );
    }
    if notes.is_preview() {
        let release = SmolStr::new(notes.major.saturating_sub(44).to_string());
        if !versions.java_preview {
            push(
                DiagnosticKind::PreviewClassFileDisabled,
                vec![name.clone(), release],
            );
        } else {
            push(
                DiagnosticKind::PreviewClassFileUse,
                vec![name.clone(), release],
            );
        }
    }
    // javac reads a malformed string leniently, with a warning, up to source
    // level 21 (`Feature.WARN_ON_ILLEGAL_UTF8`).
    if notes.invalid_utf8 && versions.java <= vlie_core::JavaVersion(21) {
        push(DiagnosticKind::ClassFileInvalidUtf8, vec![name.clone()]);
    }
    for attribute in &notes.future_attributes {
        push(
            DiagnosticKind::ClassFileFutureAttribute,
            vec![
                name.clone(),
                attribute.clone(),
                SmolStr::new(format!("{}.{}", notes.major, notes.minor)),
            ],
        );
    }
    out
}

/// The warnings javac gives as it completes the annotations of the class
/// file of `tid` in the compilation of `from`, one for each enum constant
/// they name that the compilation can't find: `unknown.enum.constant.reason`
/// the first time javac looks for an enum class the class path doesn't hold,
/// which then stays marked missing in `missing`, and `unknown.enum.constant`
/// for each later look and for a constant a found enum class doesn't
/// declare.
fn enum_constant_diagnostics(
    db: &dyn Db,
    from: vlie_salsa::FileId,
    tid: TypeId<'_>,
    versions: &vlie_core::TargetVersions,
    missing: &mut FxHashSet<SmolStr>,
) -> Vec<Diagnostic> {
    let Some(notes) = class_file_notes(db, from, tid) else {
        return Vec::new();
    };
    if notes.annotation_enum_constants.is_empty()
        || vlie_declaration_index::type_decl_from(db, from, tid)
            .rejected_at(db, versions)
            .is_some()
    {
        return Vec::new();
    }
    // javac names the class file it is reading by its file name: the
    // annotation interface's, which it completes to find the element, when
    // the compilation finds one, and else this class's (ADR-0695).
    let file_name = |binary: &str| {
        SmolStr::new(format!(
            "{}.class",
            binary.rsplit('.').next().unwrap_or(binary)
        ))
    };
    let own = binary_name(db, tid);
    let mut out = Vec::new();
    for constant in &notes.annotation_enum_constants {
        let enum_class = &constant.enum_class;
        let kind = match type_of_binary_name(db, from, enum_class) {
            None if missing.insert(enum_class.clone()) => DiagnosticKind::UnknownEnumConstantReason,
            None => DiagnosticKind::UnknownEnumConstant,
            Some(found) if !declares_member(db, from, found, &constant.constant) => {
                DiagnosticKind::UnknownEnumConstant
            }
            Some(_) => continue,
        };
        let reading = constant
            .annotation
            .as_ref()
            .filter(|a| type_of_binary_name(db, from, a).is_some())
            .map_or_else(|| file_name(&own), |a| file_name(a));
        out.push(Diagnostic::of_compilation(
            kind,
            vec![
                reading,
                SmolStr::new(enum_class.replace('$', ".")),
                constant.constant.clone(),
            ],
        ));
    }
    out
}

/// Whether the enum class `tid` declares an enum constant or field named `name`.
fn declares_member(db: &dyn Db, from: vlie_salsa::FileId, tid: TypeId<'_>, name: &str) -> bool {
    vlie_declaration_index::type_decl_from(db, from, tid)
        .members(db)
        .iter()
        .any(|m| {
            m.name.as_str() == name
                && matches!(
                    m.kind,
                    vlie_declaration_types::MemberDeclKind::EnumConstant | vlie_declaration_types::MemberDeclKind::Field { .. }
                )
        })
}

#[cfg(test)]
mod tests {
    use smol_str::SmolStr;
    use vlie_salsa::TestDb;

    use super::*;

    #[test]
    fn completed_classes_expand_shared_expression_types_once_per_file() {
        let (mut fixture, file) = TestDb::single_java(
            "class C { int f(int x) { return x + x; } int g(int y) { return y + y; } }",
        );
        fixture.seal_workspace();
        let db = fixture.db();
        // All expressions here have leaf types. Repeating any of those
        // types in either body contributes no new reachable class.
        let mut distinct = FxHashSet::default();
        for func in vlie_hir_queries::file_functions(db, file) {
            let inference = vlie_inference_bodies::inference(db, func);
            distinct.extend(inference.expr_types.values());
        }
        assert!(!distinct.is_empty());
        EXPANDED_TYPES.set(0);
        class_files_completed(db, file);
        assert_eq!(EXPANDED_TYPES.get(), distinct.len());
    }

    /// ADR-0695: another build module's source class is a class file to the
    /// module that reads it, whose notes are what its class file holds: the
    /// enum constant `@Ann(e = E.Y)` names, with `Ann` given a value, and
    /// nothing of `@Gone`, whose `SOURCE` retention keeps it out. The
    /// reading module completes `Ann` too, and the declaring module reads
    /// its own classes from source.
    #[test]
    fn another_modules_source_class_is_read_as_its_class_file() {
        let mut db = TestDb::new();
        let (_, e) = db.add_java("package p; public enum E { X, Y, Z }");
        let (_, ann) = db.add_java(
            "package p; import java.lang.annotation.*; \
             @Retention(RetentionPolicy.RUNTIME) public @interface Ann { E e() default E.X; }",
        );
        let (_, gone) = db.add_java(
            "package p; import java.lang.annotation.*; \
             @Retention(RetentionPolicy.SOURCE) public @interface Gone { E e(); }",
        );
        let (c_file, c) = db.add_java(
            "package p; public class C { @Ann(e = E.Y) public void m() {} \
             @Gone(e = E.Z) public void n() {} }",
        );
        let (use_file, user) = db.add_java("class U { p.C c; }");
        db.seal_workspace();
        let lib = SmolStr::new(":lib");
        let app = SmolStr::new(":app");
        let assignments = vlie_salsa::ModuleAssignments::new(
            db.db(),
            std::collections::BTreeMap::from([
                (e, lib.clone()),
                (ann, lib.clone()),
                (gone, lib.clone()),
                (c, lib.clone()),
                (user, app.clone()),
            ]),
            std::collections::BTreeMap::from([(lib.clone(), Vec::new()), (app, vec![lib])]),
        );
        db.db_mut().set_module_assignments(assignments);

        let notes = source_class_notes(db.db(), c_file);
        let (_, c_notes) = notes
            .iter()
            .find(|(path, _)| path.iter().map(SmolStr::as_str).eq(["C"]))
            .unwrap();
        assert_eq!(
            c_notes.annotation_enum_constants,
            vec![vlie_binary_declarations::AnnotationEnumConstant {
                annotation: Some(SmolStr::new("p.Ann")),
                enum_class: SmolStr::new("p.E"),
                constant: SmolStr::new("Y"),
            }]
        );
        assert_eq!(c_notes.annotation_types, vec![SmolStr::new("p.Ann")]);

        let names = |file| -> Vec<String> {
            class_files_completed(db.db(), file)
                .iter()
                .map(|t| binary_name(db.db(), *t))
                .filter(|n| n.starts_with("p."))
                .collect()
        };
        assert_eq!(names(use_file), ["p.Ann", "p.C"]);
        assert!(names(c_file).is_empty());
    }

    /// Compile `db`'s Java with javac 25, which reports a missing enum
    /// constant of a class file with no option.
    fn compile_with_javac_25(db: &mut TestDb) {
        let versions = vlie_core::TargetVersions {
            java: vlie_core::JavaVersion::V25,
            java_compiler: vlie_core::JavaVersion::V25,
            ..Default::default()
        };
        let versions =
            vlie_salsa::LanguageVersions::new(db.db(), std::collections::BTreeMap::new(), versions);
        db.db_mut().set_language_versions(versions);
    }

    /// A class file has no source file, so a compilation whose first file is
    /// generated gets its class-file warnings all the same.
    #[test]
    fn a_generated_first_file_keeps_the_compilations_class_file_warnings() {
        let mut db = TestDb::new();
        let (_, e) = db.add_java("package p; public enum E { X }");
        let (_, ann) = db.add_java(
            "package p; import java.lang.annotation.*; \
             @Retention(RetentionPolicy.RUNTIME) public @interface Ann { E e(); }",
        );
        let (_, c) = db.add_java("package p; public class C { @Ann(e = E.X) public void m() {} }");
        let (_, generated) = db.add_file_at(
            "target/generated-sources/G.java",
            "class G { p.C c; }",
            Language::Java,
        );
        let (_, written) = db.add_java("class U { p.C c; }");
        db.seal_workspace();
        let base = SmolStr::new(":base");
        let lib = SmolStr::new(":lib");
        let app = SmolStr::new(":app");
        // `app` depends on `lib` alone, so it can't find the enum `lib` names.
        let assignments = vlie_salsa::ModuleAssignments::new(
            db.db(),
            std::collections::BTreeMap::from([
                (e, base.clone()),
                (ann, lib.clone()),
                (c, lib.clone()),
                (generated, app.clone()),
                (written, app.clone()),
            ]),
            std::collections::BTreeMap::from([
                (base.clone(), Vec::new()),
                (lib.clone(), vec![base]),
                (app, vec![lib]),
            ]),
        );
        db.db_mut().set_module_assignments(assignments);
        compile_with_javac_25(&mut db);

        let found: Vec<_> = class_file_diagnostics(db.db())
            .iter()
            .map(|d| (d.diagnostic.kind, d.lint))
            .collect();
        // javac 25 reports the note with no lint category.
        assert!(
            found.contains(&(DiagnosticKind::UnknownEnumConstantReason, Some("always"))),
            "{found:?}"
        );
    }

    /// The enum constants a class file's annotations name are looked up only
    /// where one of the two codes about them is on in a file of the
    /// compilation (REQ-7420), and each is reported at its own level.
    #[test]
    fn enum_constants_are_looked_up_only_where_a_code_about_them_is_on() {
        use std::collections::{BTreeMap, BTreeSet};
        use vlie_diagnostics::{LevelTable, PathGlobs, PathLints, PathOverride};

        let reason = DiagnosticKind::UnknownEnumConstantReason;
        let unknown = DiagnosticKind::UnknownEnumConstant;
        let globs = |glob: &str| PathGlobs::compile(vec![glob.to_owned()]).unwrap();
        let entry = |levels: &[(DiagnosticKind, Option<Severity>)]| {
            let entry = PathOverride {
                files: globs("app/**"),
                levels: Arc::new(LevelTable {
                    rules: levels
                        .iter()
                        .map(|&(kind, level)| (kind.code().to_owned(), level))
                        .collect(),
                    ..LevelTable::default()
                }),
            };
            PathLints::new("".into(), "".into(), PathGlobs::default(), [entry].into())
        };
        let excluded =
            |glob: &str| PathLints::new("".into(), "".into(), globs(glob), Box::default());
        let hint = Some(Severity::Hint);
        for (path_lints, looked_up, expected) in [
            (
                PathLints::default(),
                true,
                vec![(reason, Severity::Warning), (unknown, Severity::Warning)],
            ),
            (excluded("app/**"), false, vec![]),
            (entry(&[(reason, None), (unknown, None)]), false, vec![]),
            // A file of the declaring module says nothing about `app`.
            (
                excluded("lib/**"),
                true,
                vec![(reason, Severity::Warning), (unknown, Severity::Warning)],
            ),
            // With one code off, the other keeps the constants it had.
            (
                entry(&[(reason, None), (unknown, hint)]),
                true,
                vec![(unknown, Severity::Hint)],
            ),
            (
                entry(&[(unknown, None)]),
                true,
                vec![(reason, Severity::Warning)],
            ),
        ] {
            let logs = Arc::new(parking_lot::Mutex::new(None));
            let mut db = TestDb::with_logs(Arc::clone(&logs));
            let mut add = |path: &str, text: &str| db.add_file_at(path, text, Language::Java);
            // `app` sees `Seen` without a constant `Gone`, and not `Hidden`.
            let (_, hidden) = add("base/p/Hidden.java", "package p; public enum Hidden { X }");
            let (_, seen) = add("lib/p/Seen.java", "package p; public enum Seen { X }");
            let (_, ann) = add(
                "lib/p/Ann.java",
                "package p; import java.lang.annotation.*; \
                 @Retention(RetentionPolicy.RUNTIME) public @interface Ann { \
                 Hidden h(); Seen s(); }",
            );
            let annotated = "package p; public class C { \
                 @Ann(h = Hidden.X, s = Seen.Gone) public void m() {} }";
            let (c_file, c) = add("lib/p/C.java", annotated);
            let (user_file, user) = add("app/U.java", "class U { p.C c; }");
            db.seal_workspace();
            let [base, lib, app] = [":base", ":lib", ":app"].map(SmolStr::new);
            let assignments = vlie_salsa::ModuleAssignments::new(
                db.db(),
                BTreeMap::from([
                    (hidden, base.clone()),
                    (seen, lib.clone()),
                    (ann, lib.clone()),
                    (c, lib.clone()),
                    (user, app.clone()),
                ]),
                BTreeMap::from([
                    (base.clone(), Vec::new()),
                    (lib.clone(), vec![base]),
                    (app, vec![lib]),
                ]),
            );
            db.db_mut().set_module_assignments(assignments);
            let config = vlie_salsa::DiagnosticsConfig::builder(
                BTreeSet::new(),
                BTreeSet::new(),
                BTreeMap::new(),
                BTreeMap::new(),
                true,
                None,
                None,
            )
            .path_lints(path_lints.clone())
            .new(db.db());
            db.db_mut().set_diagnostics_config(config);
            compile_with_javac_25(&mut db);

            let mut completed = CompletedClassFiles::new();
            completed.record_file(db.db(), user_file);
            // An edit makes the annotations of `C` be read again where the
            // evaluation asks for them.
            db.set_file_text(c_file, &annotated.replace("m()", "n()"));
            *logs.lock() = Some(Vec::new());
            let found: Vec<_> = completed
                .diagnostics(db.db())
                .into_iter()
                .map(|d| (d.diagnostic.kind, d.severity))
                .collect();
            let ran = logs.lock().take().unwrap();
            assert_eq!(found, expected, "{path_lints:?}");
            assert_eq!(
                ran.iter()
                    .any(|event| event.contains("source_class_notes(")),
                looked_up,
                "{path_lints:?}: {ran:?}"
            );
        }
    }

    /// REQ-6902: an accumulator kept across batches replaces a file's
    /// record when the file is analyzed again, keeps the other files'
    /// records, moves the compilation's sample off a forgotten file, and
    /// drops a compilation with its last file.
    #[test]
    fn a_record_replaces_the_files_earlier_one_and_forget_removes_it() {
        let mut db = TestDb::new();
        let (_, a) = db.add_java("package p; public class A {}");
        let (_, b) = db.add_java("package p; public class B {}");
        let (first_file, first) = db.add_java("class First { p.A a; }");
        let (second_file, second) = db.add_java("class Second { p.B b; }");
        db.seal_workspace();
        let lib = SmolStr::new(":lib");
        let app = SmolStr::new(":app");
        let assignments = vlie_salsa::ModuleAssignments::new(
            db.db(),
            std::collections::BTreeMap::from([
                (a, lib.clone()),
                (b, lib.clone()),
                (first, app.clone()),
                (second, app.clone()),
            ]),
            std::collections::BTreeMap::from([(lib.clone(), Vec::new()), (app, vec![lib])]),
        );
        db.db_mut().set_module_assignments(assignments);

        let classes = |completed: &CompletedClassFiles| -> Vec<String> {
            let mut names: Vec<String> = completed
                .compilations
                .values()
                .flat_map(|entry| entry.by_file.values().flatten())
                .map(|(_, fqn)| fqn.display())
                .filter(|name| name.starts_with("p."))
                .collect();
            names.sort();
            names.dedup();
            names
        };
        let mut completed = CompletedClassFiles::new();
        completed.record_file(db.db(), first_file);
        completed.record_file(db.db(), second_file);
        assert_eq!(classes(&completed), ["p.A", "p.B"]);
        assert_eq!(completed.compilations.len(), 1);

        db.set_file_text(first_file, "class First { p.B b; }");
        completed.record_file(db.db(), first_file);
        assert_eq!(
            classes(&completed),
            ["p.B"],
            "the edit replaced First's record"
        );

        completed.forget_file(first);
        let entry = completed.compilations.values().next().unwrap();
        assert_eq!(entry.sample, second, "the sample moved to the file left");
        assert_eq!(classes(&completed), ["p.B"]);

        completed.forget_file(second);
        assert!(completed.compilations.is_empty());
        assert!(completed.key_of.is_empty());
    }

    #[test]
    fn merge_subset_and_clear_preserve_compilation_entries() {
        let mut db = TestDb::new();
        let (_, a) = db.add_java("package p; public class A {}");
        let (_, b) = db.add_java("package p; public class B {}");
        let (first_file, first) = db.add_java("class First { p.A a; }");
        let (second_file, second) = db.add_java("class Second { p.B b; }");
        db.seal_workspace();
        let lib = SmolStr::new(":lib");
        let app = SmolStr::new(":app");
        let assignments = vlie_salsa::ModuleAssignments::new(
            db.db(),
            std::collections::BTreeMap::from([
                (a, lib.clone()),
                (b, lib.clone()),
                (first, app.clone()),
                (second, app.clone()),
            ]),
            std::collections::BTreeMap::from([(lib.clone(), Vec::new()), (app, vec![lib])]),
        );
        db.db_mut().set_module_assignments(assignments);

        let names = |completed: &CompletedClassFiles| -> Vec<String> {
            let mut out: Vec<String> = completed
                .compilations
                .values()
                .flat_map(|entry| entry.by_file.values().flatten())
                .map(|(_, fqn)| fqn.display())
                .filter(|name| name.starts_with("p."))
                .collect();
            out.sort();
            out.dedup();
            out
        };

        let mut base = CompletedClassFiles::new();
        base.record_file(db.db(), first_file);
        let mut delta = CompletedClassFiles::new();
        delta.record_file(db.db(), second_file);
        base.merge(delta);
        assert_eq!(names(&base), ["p.A", "p.B"]);

        let only_first = base.subset(&[first]);
        assert_eq!(names(&only_first), ["p.A"]);
        let only_second = base.subset(&[second]);
        assert_eq!(names(&only_second), ["p.B"]);

        base.clear();
        assert!(base.compilations.is_empty());
        assert!(base.key_of.is_empty());
    }

    #[test]
    fn static_named_import_completes_owning_class() {
        let mut db = TestDb::new();
        let (_, e) = db.add_java("package p; public enum E { X }");
        let (user_file, user) = db.add_java("package q; import static p.E.X; class U {}");
        db.seal_workspace();
        let lib = SmolStr::new(":lib");
        let app = SmolStr::new(":app");
        let assignments = vlie_salsa::ModuleAssignments::new(
            db.db(),
            std::collections::BTreeMap::from([(e, lib.clone()), (user, app.clone())]),
            std::collections::BTreeMap::from([(lib.clone(), Vec::new()), (app, vec![lib])]),
        );
        db.db_mut().set_module_assignments(assignments);

        let completed: Vec<String> = class_files_completed(db.db(), user_file)
            .iter()
            .map(|t| binary_name(db.db(), *t))
            .collect();
        assert!(
            completed.iter().any(|name| name == "p.E"),
            "import static p.E.X should complete p.E, got {completed:?}"
        );
    }

    #[test]
    fn sample_is_always_lowest_file_id_across_record_merge_subset_forget() {
        let mut db = TestDb::new();
        let (f1, id1) = db.add_java("package p; class A {}");
        let (f2, id2) = db.add_java("package p; class B {}");
        let (f3, id3) = db.add_java("package p; class C {}");
        db.seal_workspace();

        let sample_of =
            |acc: &CompletedClassFiles| acc.compilations.values().next().map(|entry| entry.sample);

        // Record in reverse order: sample must still be id1.
        let mut rev = CompletedClassFiles::new();
        rev.record_file(db.db(), f3);
        rev.record_file(db.db(), f2);
        rev.record_file(db.db(), f1);
        assert_eq!(sample_of(&rev), Some(id1));

        // Subset in reverse order: sample must still be id2.
        let sub = rev.subset(&[id3, id2]);
        assert_eq!(sample_of(&sub), Some(id2));

        // Merge in reverse order: sample must drop to id1.
        let mut merged = sub;
        let mut only_first = CompletedClassFiles::new();
        only_first.record_file(db.db(), f1);
        merged.merge(only_first);
        assert_eq!(sample_of(&merged), Some(id1));

        // Forget lowest file: sample advances to id2.
        merged.forget_file(id1);
        assert_eq!(sample_of(&merged), Some(id2));
    }

    #[test]
    fn declares_member_ignores_enum_methods_named_like_missing_constant() {
        let mut db = TestDb::new();
        let (_, e_id) = db.add_java("package p; public enum E { X; public void Y() {} }");
        db.seal_workspace();
        let e_tid = vlie_declaration_index::resolve_type_id_from(db.db(), e_id, "p", "E").expect("enum E");
        assert!(declares_member(db.db(), e_id, e_tid, "X"));
        assert!(!declares_member(db.db(), e_id, e_tid, "Y"));
    }
}
