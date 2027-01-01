// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source-path and compilation placement checks for named modules.

use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;

use super::ModuleGraph;

/// J25014 — a source file with type declarations but no `package`, in a
/// module's directory on a module source path.
///
/// JLS §7.4.2 forbids the unnamed package only *in a named module*, and
/// javac enforces it only in its multi-module mode: compiled in its
/// single-module mode beside the module's `module-info.java`, a file with no
/// package declaration compiles, as javac 25 confirms. A file in the unnamed
/// module, such as byte-buddy's own `.mvn/wrapper/
/// MavenWrapperDownloader.java`, may omit it too.
pub(super) fn emit_unnamed_package(
    db: &dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    out: &mut Vec<Diagnostic>,
) {
    if !matches!(
        placement(db, file),
        Some(vlie_salsa::ModulePlacement::SourcePath { .. })
    ) {
        return;
    }
    let has_package = root
        .children()
        .any(|c| c.kind() == SyntaxKind::PACKAGE_DECL);
    if has_package {
        return;
    }
    // Only flag files that actually declare a top-level type.
    let first_type = root.children().find(|c| {
        matches!(
            c.kind(),
            SyntaxKind::CLASS_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
                | SyntaxKind::ANNOTATION_DECL
        )
    });
    if let Some(ty) = first_type {
        out.push(Diagnostic::new(
            DiagnosticKind::UnnamedPackageInNamedModule,
            ty.text_range(),
        ));
    }
}

/// Whether `file`, which no placement and no module owns, compiles with a
/// `--module-source-path`, so javac's multi-module mode finds it in no
/// module's directory (ADR-0547).
pub(super) fn outside_module_source_path(
    db: &dyn Db,
    file: SourceFile,
    graph: &ModuleGraph,
) -> bool {
    placement(db, file).is_none()
        && graph.owner(db, file).is_none()
        && vlie_salsa::javac_options_of(db, file.file_id(db))
            .module_source_path
            .is_some()
}

/// Whether `file` is compiled into a named module in javac's single-module
/// mode with a source path given, and lies on no entry of it (ADR-0570). The
/// module is named when the compilation compiles a descriptor no placement
/// moves, or, with none, when the source path holds one at an entry's root,
/// as `ModuleFinder.findSingleModule` reads it. A file the build patches
/// into a module lies in the patch location, and a file under the
/// compilation's class output directory (`-d`) lies in `CLASS_OUTPUT`, both
/// of which javac's `Modules.checkSourceLocation` accepts.
pub(super) fn file_not_on_source_path(db: &dyn Db, file: SourceFile, graph: &ModuleGraph) -> bool {
    let own = file.file_id(db);
    if placement(db, file).is_some()
        || db
            .source_paths()
            .and_then(|p| p.entries_of(db, own))
            .is_none()
        || vlie_source_index::source_path::on_source_path(db, own, file.path(db))
        || on_class_output_dir(db, file)
    {
        return false;
    }
    let compiles_descriptor = graph
        .modules
        .iter()
        .flat_map(|m| m.descriptors.iter())
        .any(|d| {
            vlie_item_tree::same_compilation(db, own, d.file)
                && db
                    .lookup_file(d.file)
                    .is_some_and(|descriptor| placement(db, descriptor).is_none())
        });
    compiles_descriptor || vlie_source_index::source_path::module_on_source_path(db, own)
}

/// Whether `file` lies under its compilation's class output directory (`-d`),
/// which javac's `Modules.checkSourceLocation` exempts from the source-path
/// check.
fn on_class_output_dir(db: &dyn Db, file: SourceFile) -> bool {
    let own = file.file_id(db);
    let Some(compilations) = db.file_compilations() else {
        return false;
    };
    let Some(id) = compilations.compilation_of(db, own) else {
        return false;
    };
    let Some(output_dir) = compilations
        .compilations(db)
        .get(&id)
        .and_then(|c| c.class_output_dir.as_deref())
    else {
        return false;
    };
    path_under_dir(file.path(db), output_dir)
}

/// Whether `/`-separated logical `path` lies inside `dir`.
pub(super) fn path_under_dir(path: &str, dir: &std::path::Path) -> bool {
    use std::path::Component;

    if dir.as_os_str().is_empty() {
        return false;
    }
    let mut prefix = String::new();
    let mut has_root = false;
    let mut segments: Vec<std::borrow::Cow<'_, str>> = Vec::new();
    for comp in dir.components() {
        match comp {
            Component::Prefix(p) => {
                prefix.push_str(&p.as_os_str().to_string_lossy());
            }
            Component::RootDir => {
                has_root = true;
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if segments.pop().is_none() && !has_root {
                    return false;
                }
            }
            Component::Normal(s) => {
                segments.push(s.to_string_lossy());
            }
        }
    }
    if has_root {
        prefix.push('/');
    }
    for (i, seg) in segments.iter().enumerate() {
        if i > 0 || (!prefix.is_empty() && !prefix.ends_with('/')) {
            prefix.push('/');
        }
        prefix.push_str(seg);
    }
    if prefix.is_empty() {
        // Normalized to the relative root (such as `.` or `target/..`): matches
        // any non-empty relative logical path, not an absolute or drive-prefixed one.
        let is_drive_prefixed = path
            .as_bytes()
            .get(..2)
            .is_some_and(|b| b[0].is_ascii_alphabetic() && b[1] == b':');
        return !path.is_empty() && !path.starts_with('/') && !is_drive_prefixed;
    }
    if prefix.ends_with('/') {
        return path.starts_with(prefix.as_str()) && path.len() > prefix.len();
    }
    path.strip_prefix(prefix.as_str())
        .is_some_and(|rest| rest.starts_with('/'))
}

/// Where the project model places `file` in the module system.
pub(super) fn placement(db: &dyn Db, file: SourceFile) -> Option<vlie_salsa::ModulePlacement> {
    db.module_placements()?.placement_of(db, file.file_id(db))
}

/// Whether a descriptor `file` on a module source path declares module
/// `name` that another directory of the module source path, one javac reads
/// first, declares too.
pub(super) fn declared_earlier_on_source_path(
    db: &dyn Db,
    graph: &ModuleGraph,
    name: &str,
    file: SourceFile,
) -> bool {
    let Some(node) = graph.by_name(name) else {
        return false;
    };
    node.descriptors
        .iter()
        .filter(|d| d.file != file.file_id(db))
        .filter(|d| vlie_item_tree::same_compilation(db, d.file, file.file_id(db)))
        .filter_map(|d| db.lookup_file(d.file))
        .any(|other| {
            matches!(
                placement(db, other),
                Some(vlie_salsa::ModulePlacement::SourcePath { .. })
            ) && other.path(db) < file.path(db)
        })
}

/// Whether a descriptor `file` placed on no module source path shares its
/// compilation with another descriptor javac reads first, which makes the
/// compilation hold two modules where it can hold one.
pub(super) fn second_module_of_compilation(
    db: &dyn Db,
    graph: &ModuleGraph,
    file: SourceFile,
) -> bool {
    let Some(compilations) = db.file_compilations() else {
        return false;
    };
    let Some(own) = compilations.compilation_of(db, file.file_id(db)) else {
        return false;
    };
    graph
        .modules
        .iter()
        .flat_map(|m| m.descriptors.iter())
        .filter(|d| d.file != file.file_id(db))
        .filter(|d| compilations.compilation_of(db, d.file).as_ref() == Some(&own))
        .filter_map(|d| db.lookup_file(d.file))
        .any(|other| placement(db, other).is_none() && other.path(db) < file.path(db))
}
