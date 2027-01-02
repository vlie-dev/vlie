// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The diagnostic for a Java class type, written in a declaration's
//! signature, that names no type: which of `J06003`, `J06010`, `J06007` and
//! `J06001` javac reports, and where. Each caller looks the type's names up
//! in the scopes where it is written, a named class's through the item tree
//! and a local or anonymous class's through the scopes inference reads, and
//! asks here only once those scopes answer nothing.

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_salsa::Db;

use vlie_name_resolution::FileImportMap;

/// A class type as written: each of its names, the range of each, and where
/// each `.` between two names starts, so the `.` before name `i` is
/// `dots[i - 1]`.
#[derive(Copy, Clone, Debug)]
pub struct WrittenTypeName<'a> {
    /// The names, the qualifier's first.
    pub names: &'a [&'a str],
    /// The range of each name, as many as [`Self::names`].
    pub segments: &'a [rowan::TextRange],
    /// Where each `.` between two names starts.
    pub dots: &'a [rowan::TextSize],
}

/// The diagnostic for `written`, a type in a signature of the file
/// `file_import_map` maps whose first name no scope where it is written
/// names, and, when it is qualified, no prefix of whose names names a type.
///
/// A simple name is `J06003` when two member types the classes around it
/// inherit, `ambiguous_member_type` (JLS 8.5), or two on-demand imports, the
/// implicit `java.lang.*` among them (JLS 7.5.2), make two types visible
/// under it; `J06010` when javac reads its class from a source path file that
/// doesn't declare it (ADR-0570); and `J06007` otherwise, each at the name.
///
/// A qualified name's qualifier is read as a package (JLS 6.5.5.2), as
/// javac's `Resolve.SymbolNotFoundError` reads it: `J06010` for a source path
/// file without the class, `J06007` at the last name for a missing type of a
/// package that exists, and `J06001` over the qualifier for a missing
/// package, each reported at the `.` before the last name. javac names a
/// missing package only when no type of it has been read, and never a
/// package whose simple name is `java`; a directory of the source path that
/// lists a file is a package it can read.
pub fn unresolved_type_name<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    written: WrittenTypeName<'_>,
    ambiguous_member_type: bool,
) -> Option<Diagnostic> {
    let file = file_import_map.file;
    let (&last_name, qualifier) = written.names.split_last()?;
    let last = qualifier.len();
    let last_range = *written.segments.get(last)?;
    if qualifier.is_empty() {
        // The parser owns J01087 for a restricted identifier in type
        // position. Its recorded javac position can differ from the type's
        // range, so do not issue a second unresolved-type error here.
        if vlie_salsa::resolve_target_versions(db, file)
            .java
            .restricts_type_name(last_name)
        {
            return None;
        }
        if ambiguous_member_type
            || vlie_name_resolution::on_demand_types(db, file_import_map, last_name).len() > 1
        {
            return Some(Diagnostic::new(
                DiagnosticKind::AmbiguousReference,
                last_range,
            ));
        }
        if let Some((class, source)) =
            crate::source_path::simple_name_without_class(db, file, file_import_map, last_name)
        {
            return Some(Diagnostic::with_args(
                DiagnosticKind::SourceFileWithoutClass,
                last_range,
                [class, source],
            ));
        }
        return Some(Diagnostic::with_args(
            DiagnosticKind::UnresolvedTypeRef,
            last_range,
            [SmolStr::new(last_name)],
        ));
    }
    let package = qualifier.join(".");
    let class = format!("{package}.{last_name}");
    let package_exists = qualifier.last() == Some(&"java")
        || vlie_declaration_index::package_declares_types(db, &package)
        || crate::source_path::package_on_source_path(db, file, &package);
    let diagnostic = if let Some(source) = crate::source_path::file_without_class(db, file, &class)
    {
        Diagnostic::with_args(
            DiagnosticKind::SourceFileWithoutClass,
            last_range,
            [SmolStr::new(class), source],
        )
    } else if package_exists {
        Diagnostic::with_args(
            DiagnosticKind::UnresolvedTypeRef,
            last_range,
            [SmolStr::new(last_name)],
        )
    } else {
        let range = written.segments[..last]
            .iter()
            .copied()
            .reduce(|a, b| a.cover(b))
            .expect("invariant: qualifier is non-empty");
        Diagnostic::with_args(
            DiagnosticKind::UnresolvedQualifierSegment,
            range,
            [SmolStr::new(package)],
        )
    };
    Some(match written.dots.get(last - 1) {
        Some(&dot) => diagnostic.with_reported_at(dot),
        None => diagnostic,
    })
}
