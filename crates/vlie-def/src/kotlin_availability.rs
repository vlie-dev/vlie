// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! API-version availability of Kotlin callable declarations.

use vlie_common::{FileId, KotlinVersion};
use vlie_salsa::{Db, DeclOrigin, TypeId};

use crate::{Annotation, ImportItem, MemberItem, Name};

/// Whether a callable's annotation facts permit it at the reader's API version.
/// Source annotation names are interpreted in their declaring file; decoded
/// binary annotation names are already qualified.
pub fn kotlin_annotations_available(
    db: &dyn Db,
    source: Option<FileId>,
    annotations: &[Annotation],
    api: KotlinVersion,
) -> bool {
    let annotation = |class: &str| {
        annotations.iter().find(|a| {
            a.use_site
                .as_ref()
                .is_none_or(|target| target.as_str() == "property")
                && annotation_is(db, source, a, class)
        })
    };
    if annotation("SinceKotlin")
        .and_then(|a| version(a, "version", 0))
        .is_some_and(|since| api < since)
        && annotation("WasExperimental").is_none()
    {
        return false;
    }
    let Some(deprecated) = annotation("Deprecated") else {
        return true;
    };
    if let Some(versioned) = annotation("DeprecatedSinceKotlin") {
        return version(versioned, "hiddenSince", 2).is_none_or(|hidden| api < hidden);
    }
    !argument(deprecated, "level", 2)
        .and_then(|arg| arg.enum_constant.as_ref())
        .is_some_and(|entry| entry.as_str() == "HIDDEN")
}

fn argument<'a>(
    annotation: &'a Annotation,
    name: &str,
    position: usize,
) -> Option<&'a crate::AnnotationArgument> {
    annotation
        .arguments
        .iter()
        .enumerate()
        .find_map(|(index, arg)| {
            (arg.name
                .as_ref()
                .map_or(index == position, |key| key.as_str() == name))
            .then_some(arg)
        })
}

fn version(annotation: &Annotation, name: &str, position: usize) -> Option<KotlinVersion> {
    argument(annotation, name, position)?
        .string_value
        .as_ref()?
        .parse()
        .ok()
}

fn annotation_is(
    db: &dyn Db,
    source: Option<FileId>,
    annotation: &Annotation,
    class: &str,
) -> bool {
    let kotlin_package = |path: &[Name]| path.len() == 1 && path[0].as_str() == "kotlin";
    if let Some(qualifier) = &annotation.qualifier {
        return annotation.name.as_str() == class && kotlin_package(qualifier);
    }
    let Some(source) = source.and_then(|id| db.lookup_file(id)) else {
        return false;
    };
    if !source.language(db).is_kotlin() {
        return false;
    }
    // Import existence itself reads availability; use the raw header and
    // type index here, so resolving an annotation never re-enters it.
    let header = crate::queries::file_header(db, source);
    let name = annotation.name.as_str();
    for import in header.imports.iter() {
        if let ImportItem::Named { path, alias } = import
            && alias
                .as_ref()
                .or_else(|| path.last())
                .is_some_and(|n| n.as_str() == name)
        {
            return path.len() == 2 && kotlin_package(&path[..1]) && path[1].as_str() == class;
        }
    }
    if name != class {
        return false;
    }
    let package = header
        .package
        .as_ref()
        .map(|p| {
            p.segments()
                .iter()
                .map(Name::as_str)
                .collect::<Vec<_>>()
                .join(".")
        })
        .unwrap_or_default();
    if package == "kotlin" {
        return true;
    }
    let file = source.file_id(db);
    let index = crate::ScopedTypeIndex::new(db, file);
    let declares = |package: &str| {
        !index.lookup(package, name).is_empty()
            || crate::classpath_type_id_from(db, file, package, name).is_some()
    };
    if declares(&package) {
        return false;
    }
    // Written star imports take precedence over the default Kotlin imports.
    for import in header.imports.iter() {
        if let ImportItem::Star { path } = import
            && !kotlin_package(path)
            && declares(&path.iter().map(Name::as_str).collect::<Vec<_>>().join("."))
        {
            return false;
        }
    }
    true
}

/// Whether a source member's annotation facts permit it in Kotlin lookup.
pub fn kotlin_source_member_available(
    db: &dyn Db,
    source: FileId,
    member: &MemberItem,
    api: KotlinVersion,
) -> bool {
    let annotations = match member {
        MemberItem::Method(f) => &f.annotations,
        MemberItem::Property(p) => &p.annotations,
        MemberItem::Constructor(c) => &c.annotations,
        _ => return true,
    };
    kotlin_annotations_available(db, Some(source), annotations, api)
}

/// Whether a declaration-provider member is available to Kotlin code at `api`.
pub fn kotlin_member_available(
    db: &dyn Db,
    owner: TypeId<'_>,
    member: &crate::MemberDecl,
    api: KotlinVersion,
) -> bool {
    let source = match owner.origin(db) {
        DeclOrigin::Source(file) => Some(file),
        _ => None,
    };
    kotlin_annotations_available(db, source, &member.annotations, api)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annotation_facts_gate_properties_and_preserve_experimental_apis() {
        let (db, file) = vlie_salsa::TestDb::single_kotlin(
            r#"
            @kotlin.Deprecated("old", level = DeprecationLevel.HIDDEN)
            val hidden: Long = 1L
            @kotlin.SinceKotlin("2.0")
            val future: Long = 1L
            @kotlin.SinceKotlin("2.0")
            @kotlin.WasExperimental(Marker::class)
            val experimental: Long = 1L
        "#,
        );
        let db = db.db();
        let tree = crate::queries::item_tree(db, file);
        let properties = tree.items.iter().filter_map(|item| match item {
            crate::Item::Property(property) => Some(property),
            _ => None,
        });
        let actual: Vec<_> = properties
            .map(|property| {
                kotlin_annotations_available(db, None, &property.annotations, KotlinVersion::V1_7)
            })
            .collect();
        assert_eq!(actual, [false, false, true]);
    }
}
