// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The permitted direct subtypes of a sealed class or interface, the one
//! answer the sealed-subtype check (J14016) and switch exhaustiveness (J22001,
//! J22002) both read, for source and classpath types alike.

use vlie_item_tree::queries::item_tree;
use vlie_salsa::{Db, DeclOrigin, Language, TypeId};

use crate::receivers::resolve_supertype_ref_in;

/// The direct subtypes `tid` permits, as code in `from_file` sees them, or
/// `None` when `tid` isn't sealed there or is declared in Kotlin source.
///
/// A source type lists them in its `permits` clause when its declaring file's
/// release parses `sealed` classes (`JavaFeature::SealedClasses.parsed_in`),
/// or, with none (or where the clause isn't parsed), permits every class and
/// interface of its own compilation unit that directly extends or implements
/// it (JLS 8.1.6, 9.1.4). A class file lists them in its `PermittedSubclasses`
/// attribute. A permitted name that doesn't resolve is left out. Where
/// `from_file`'s release doesn't parse sealed classes, javac reads no
/// `PermittedSubclasses` and treats nothing as sealed.
pub fn permitted_subtypes<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    from_file: vlie_salsa::FileId,
) -> Option<Vec<TypeId<'db>>> {
    if !vlie_core::JavaFeature::SealedClasses
        .parsed_in(&vlie_salsa::resolve_target_versions(db, from_file))
    {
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
            let decl = vlie_declaration_index::type_decl_from(db, from_file, tid);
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
    let loc = vlie_declaration_index::locate_class_path(tree, &fqn.class_path)?;
    let cls = vlie_declaration_index::navigate_class_item(tree, &loc)?;
    if !cls.modifiers.is_sealed() && !cls.is_implicitly_sealed_enum() {
        return None;
    }
    // The collector fills an omitted `permits` clause with the file's direct
    // subtypes (JLS 8.1.6), so the list is read the same whether written or
    // implied, and an empty one permits nothing.
    //
    // JLS 6.3: a sealed class's own member types are not in scope in its
    // `permits` clause, so each name resolves in the enclosing scope.
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from_file);
    let mut types = Vec::with_capacity(cls.permits.len());
    let mut complete = true;
    for permit in cls.permits.iter() {
        let Some(resolved) =
            resolve_supertype_ref_in(db, view, tid, permit).filter(|&resolved| resolved != tid)
        else {
            complete = false;
            continue;
        };
        if !types.contains(&resolved) {
            types.push(resolved);
        }
    }
    Some((types, complete))
}
