// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The permitted direct subtypes of a sealed class or interface, the one
//! answer the sealed-subtype check (J14016) and switch exhaustiveness (J22001,
//! J22002) both read, for source and classpath types alike.

use vlie_def::queries::item_tree;
use vlie_salsa::{Db, DeclOrigin, Language, TypeId};

use crate::import_map::file_import_map;
use crate::receivers::resolve_type_ref_to_id_in_class_scope;

/// The direct subtypes `tid` permits, as code in `from_file` sees them, or
/// `None` when `tid` isn't sealed there or is declared in Kotlin source.
///
/// A source type lists them in its `permits` clause, or, with none, permits
/// every class and interface of its own compilation unit that directly
/// extends or implements it (JLS 8.1.6, 9.1.4). A class file lists them in
/// its `PermittedSubclasses` attribute. A permitted name that doesn't resolve
/// is left out. Sealed types arrived in Java 17: below it javac parses no
/// `sealed` modifier and reads no `PermittedSubclasses`, so nothing is sealed.
pub fn permitted_subtypes<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    from_file: vlie_salsa::FileId,
) -> Option<Vec<TypeId<'db>>> {
    if vlie_salsa::resolve_target_versions(db, from_file).java < vlie_common::JavaVersion::V17 {
        return None;
    }
    permitted_subtypes_with_completeness(db, tid, from_file).map(|(types, _)| types)
}

/// The resolved permitted subtypes and whether every declared name resolved.
/// Kotlin reads this information independently of the reader's Java release.
pub fn permitted_subtypes_with_completeness<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    from_file: vlie_salsa::FileId,
) -> Option<(Vec<TypeId<'db>>, bool)> {
    let file = match tid.origin(db) {
        DeclOrigin::Source(file) => file,
        DeclOrigin::Bytecode => {
            let decl = vlie_def::type_decl_from(db, from_file, tid);
            let types = decl.permitted_subtypes(db)?.to_vec();
            let complete = decl.declared_permitted_subtype_count() == Some(types.len());
            return Some((types, complete));
        }
        _ => return None,
    };
    let sf = db.lookup_file(file)?;
    // A Kotlin sealed class permits subclasses anywhere in its package and
    // module, which no single file shows.
    if sf.language(db) != Language::Java {
        return None;
    }
    let tree = item_tree(db, sf);
    let fqn = tid.fqn(db);
    let loc = vlie_def::locate_class_path(tree, &fqn.class_path)?;
    let cls = vlie_def::navigate_class_item(tree, &loc)?;
    if !cls.modifiers.is_sealed() && !cls.is_implicitly_sealed_enum() {
        return None;
    }
    // The collector fills an omitted `permits` clause with the file's direct
    // subtypes (JLS 8.1.6), so the list is read the same whether written or
    // implied, and an empty one permits nothing.
    let fim = file_import_map(db, sf);
    let types: Vec<_> = cls
        .permits
        .iter()
        .filter_map(|p| resolve_type_ref_to_id_in_class_scope(db, &fim, p, &fqn.class_path))
        .filter(|&p| p != tid)
        .collect();
    let complete = types.len() == cls.permits.len();
    Some((types, complete))
}
