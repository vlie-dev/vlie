// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What javac's `ClassReader` reports about the class files of one
//! compilation, and the level of each code there.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_salsa::{CheckedFiles, Db, TypeId};

use super::{binary_name, class_file_notes, type_of_binary_name};
use crate::compilation::CompilationDiagnostic;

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
pub(super) struct ClassFileLevels(Vec<(DiagnosticKind, Severity)>);

impl ClassFileLevels {
    /// The levels in the compilation of `from`, or, where the project model
    /// names none, in `files`, the files that complete its class files. A
    /// class file has no source file, so whether the build generates a file
    /// decides nothing.
    pub(super) fn of(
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

/// Adds what javac reports while it reads `classes`, the class files one
/// compilation of `module` completes, in the order of their binary names.
pub(super) fn collect<'db>(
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
                smol_str::format_smolstr!("{}.{}", notes.major, notes.minor),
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
        smol_str::format_smolstr!("{}.class", binary.rsplit('.').next().unwrap_or(binary))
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
                    vlie_declaration_types::MemberDeclKind::EnumConstant
                        | vlie_declaration_types::MemberDeclKind::Field { .. }
                )
        })
}
