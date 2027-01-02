// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Mapped Java super-member filtering for Kotlin override scopes.

use rustc_hash::FxHashSet;
use vlie_declaration_index::ClassViewKey;
use vlie_salsa::Db;
use vlie_type_model::{Nullability, Type, TypeKind};

/// The mapped Kotlin declarations that can already represent a Java method.
/// A read-only collection also accounts for its mutable counterpart's
/// declared functions, including those declared by its mapped supertypes.
fn mapped_declarations<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    kotlin: vlie_salsa::TypeId<'db>,
) -> Vec<vlie_salsa::TypeId<'db>> {
    let own = Type::new(
        db,
        TypeKind::Applied {
            base: kotlin,
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let supers = vlie_type_hierarchy::supertypes::parameterized_supertypes(db, view, own);
    let mut seen = FxHashSet::default();
    let mut declarations = Vec::new();
    if seen.insert(kotlin) {
        declarations.push(kotlin);
    }
    for ty in supers.iter() {
        if let TypeKind::Applied { base, .. } = ty.kind(db)
            && base.fqn_ref(db).package.starts_with("kotlin")
            && seen.insert(*base)
        {
            declarations.push(*base);
        }
    }
    let counterparts: Vec<_> = declarations
        .iter()
        .filter_map(|class| {
            let fqn = class.fqn_ref(db);
            if fqn.package != "kotlin.collections" {
                return None;
            }
            let name = match &fqn.class_path[..] {
                [name] if !name.starts_with("Mutable") => {
                    format!("kotlin.collections.Mutable{name}")
                }
                [map, entry] if map == "Map" && entry == "Entry" => {
                    "kotlin.collections.MutableMap.MutableEntry".to_owned()
                }
                _ => return None,
            };
            vlie_name_resolution::mapped_kotlin_class(db, view, &name, |package, name| {
                vlie_declaration_index::resolve_type_id_in_view(db, view, package, name)
            })
        })
        .collect();
    for class in counterparts {
        if seen.insert(class) {
            declarations.push(class);
        }
    }
    declarations
}

/// Whether an own Java instance method contributes to the mapped Kotlin
/// override and super-call scope. The Java declaration keeps its identity.
pub fn mapped_java_super_member<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    kotlin: vlie_salsa::TypeId<'db>,
    java: vlie_salsa::TypeId<'db>,
    index: u32,
) -> bool {
    use vlie_declaration_types::MemberDeclKind;
    use vlie_item_tree::{Modifiers, Name, Visibility};
    let java_decl = vlie_declaration_index::type_decl_in(db, view, java);
    let Some(member) = java_decl.member(db, index) else {
        return false;
    };
    let MemberDeclKind::Method { .. } = &member.kind else {
        return false;
    };
    if member.modifiers.contains(Modifiers::STATIC)
        || !matches!(
            member.visibility,
            Visibility::Public | Visibility::Protected
        )
    {
        return false;
    }
    let Some(descriptor) = java_decl.jvm_member_descriptor(index) else {
        return false;
    };
    let kotlin_fqn = kotlin.fqn_ref(db);
    if !vlie_declaration_types::mapped_java_super_signature(
        &kotlin_fqn.display(),
        &java.fqn_ref(db).display(),
        member.name.as_str(),
        descriptor,
    ) {
        return false;
    }
    // A final Kotlin classifier cannot be a legal supertype. Its visible
    // Java additions belong to ordinary lookup only.
    if vlie_declaration_index::type_decl_in(db, view, kotlin)
        .modifiers(db)
        .contains(Modifiers::FINAL)
    {
        return false;
    }
    let mut erased: Option<Option<Box<[String]>>> = None;
    let property = descriptor
        .starts_with("()")
        .then(|| vlie_item_tree::jvm_names::kotlin_property_of_java_getter(member.name.as_str()))
        .flatten()
        .map(Name::new);
    for owner in mapped_declarations(db, view, kotlin) {
        let decl = vlie_declaration_index::type_decl_in(db, view, owner);
        if let Some(property) = &property
            && decl
                .members_named_in(db, vlie_salsa::Language::Kotlin, property)
                .iter()
                .any(|m| matches!(m.kind, MemberDeclKind::Property { .. }))
        {
            return false;
        }
        for other in decl
            .members_named_in(db, vlie_salsa::Language::Kotlin, &member.name)
            .iter()
        {
            if !matches!(other.kind, MemberDeclKind::Method { .. })
                || other.modifiers.contains(Modifiers::STATIC)
            {
                continue;
            }
            if decl.jvm_member_descriptor(other.member_index) == Some(descriptor)
                || erased
                    .get_or_insert_with(|| {
                        vlie_type_relations::member_parameters::erased_parameter_names_given(
                            db, view, java, index, None,
                        )
                    })
                    .as_ref()
                    .is_some_and(|erased| {
                        vlie_type_relations::member_parameters::erased_parameter_names_given(
                            db,
                            view,
                            owner,
                            other.member_index,
                            None,
                        )
                        .as_ref()
                            == Some(erased)
                    })
            {
                return false;
            }
        }
    }
    true
}
