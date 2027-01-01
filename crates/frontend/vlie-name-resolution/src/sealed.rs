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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use vlie_core::{JavaVersion, TargetVersions};
    use vlie_salsa::{LanguageVersions, TestDb};

    use super::{permitted_subtypes, permitted_subtypes_with_completeness};
    use crate::import_map::file_import_map;
    use crate::resolve_type_ref_to_id;

    #[test]
    fn permitted_subtypes_uses_implied_list_when_declaring_file_ignores_permits() {
        let mut db = TestDb::new();
        let (shape_sf, shape_file) = db.add_java(
            "sealed class Shape permits Circle {}\n\
             final class Circle extends Shape {}\n\
             final class Square extends Shape {}\n",
        );
        let (_reader_sf, reader_file) = db.add_java("class Use {}\n");
        db.seal_workspace();

        let mut per_file = BTreeMap::new();
        per_file.insert(
            shape_file,
            TargetVersions {
                java: JavaVersion::V16,
                java_compiler: JavaVersion::V25,
                ..TargetVersions::default()
            },
        );
        per_file.insert(
            reader_file,
            TargetVersions {
                java: JavaVersion::V17,
                java_compiler: JavaVersion::V25,
                ..TargetVersions::default()
            },
        );
        let lv = LanguageVersions::new(db.db(), per_file, TargetVersions::default());
        db.db_mut().set_language_versions(lv);

        let map = file_import_map(db.db(), shape_sf);
        let shape_id = resolve_type_ref_to_id(
            db.db(),
            &map,
            &vlie_item_tree::TypeRef::named(Vec::new(), vlie_item_tree::Name::new("Shape")),
        )
        .expect("Shape TypeId");

        // Within the release-16 file itself, nothing is sealed.
        assert!(permitted_subtypes(db.db(), shape_id, shape_file).is_none());

        // From a release-17 reader (or Kotlin via `permitted_subtypes_with_completeness`),
        // the declaring file's unread `permits Circle` is replaced by the
        // compilation unit's implied subtypes `[Circle, Square]`.
        let (types, complete) =
            permitted_subtypes_with_completeness(db.db(), shape_id, reader_file)
                .expect("permitted subtypes");
        assert!(complete);
        let names: Vec<_> = types
            .iter()
            .map(|id| {
                id.fqn(db.db())
                    .class_path
                    .last()
                    .unwrap()
                    .as_str()
                    .to_string()
            })
            .collect();
        assert_eq!(names, vec!["Circle", "Square"]);
        assert_eq!(
            permitted_subtypes(db.db(), shape_id, reader_file),
            Some(types)
        );
    }

    #[test]
    fn permitted_subtypes_reads_written_clause_in_compiler_preview_release() {
        let mut db = TestDb::new();
        let (shape_sf, shape_file) = db.add_java(
            "sealed class Shape permits Circle {}\n\
             final class Circle extends Shape {}\n\
             final class Square extends Shape {}\n",
        );
        db.seal_workspace();

        let lv = LanguageVersions::new(
            db.db(),
            BTreeMap::new(),
            TargetVersions {
                java: JavaVersion::V16,
                java_compiler: JavaVersion::V16,
                ..TargetVersions::default()
            },
        );
        db.db_mut().set_language_versions(lv);

        let map = file_import_map(db.db(), shape_sf);
        let shape_id = resolve_type_ref_to_id(
            db.db(),
            &map,
            &vlie_item_tree::TypeRef::named(Vec::new(), vlie_item_tree::Name::new("Shape")),
        )
        .expect("Shape TypeId");

        let types = permitted_subtypes(db.db(), shape_id, shape_file).expect("sealed in preview");
        let names: Vec<_> = types
            .iter()
            .map(|id| {
                id.fqn(db.db())
                    .class_path
                    .last()
                    .unwrap()
                    .as_str()
                    .to_string()
            })
            .collect();
        assert_eq!(names, vec!["Circle"]);
    }

    #[test]
    fn sealed_permits_does_not_resolve_own_nested_class() {
        let mut db = TestDb::new();
        let (sf, file) = db.add_java(
            "sealed class Outer permits Nested, Outer.RealSub, Outer.RealSub {\n\
                 final class Nested extends Outer {}\n\
                 final class RealSub extends Outer {}\n\
             }\n\
             sealed class Dup permits Sub, Sub {}\n\
             final class Sub extends Dup {}\n",
        );
        db.seal_workspace();

        let map = file_import_map(db.db(), sf);
        let outer_id = resolve_type_ref_to_id(
            db.db(),
            &map,
            &vlie_item_tree::TypeRef::named(Vec::new(), vlie_item_tree::Name::new("Outer")),
        )
        .expect("Outer TypeId");
        let (types, complete) =
            permitted_subtypes_with_completeness(db.db(), outer_id, file).expect("Outer sealed");
        assert!(
            !complete,
            "bare Nested must not resolve in Outer's permits clause"
        );
        let names: Vec<_> = types
            .iter()
            .map(|id| id.fqn(db.db()).class_path.join("."))
            .collect();
        assert_eq!(names, vec!["Outer.RealSub"]);

        let dup_id = resolve_type_ref_to_id(
            db.db(),
            &map,
            &vlie_item_tree::TypeRef::named(Vec::new(), vlie_item_tree::Name::new("Dup")),
        )
        .expect("Dup TypeId");
        let (dup_types, dup_complete) =
            permitted_subtypes_with_completeness(db.db(), dup_id, file).expect("Dup sealed");
        assert!(dup_complete);
        let dup_names: Vec<_> = dup_types
            .iter()
            .map(|id| id.fqn(db.db()).class_path.join("."))
            .collect();
        assert_eq!(dup_names, vec!["Sub"]);
    }
}
