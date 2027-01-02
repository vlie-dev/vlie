// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Canonical owners of method type parameters across declaration views.

use smol_str::SmolStr;
use vlie_salsa::{Db, DeclOrigin, FileId, FqName, TypeId};

use super::{
    ClassViewKey, SourceView, bytecode_class_stub, class_copies, class_copy_in, declarations_in,
    is_kotlin_source, locate_class_path, source_facade_name,
};
use vlie_declaration_types::ItemLoc;
use vlie_item_tree::item_tree::Item;

/// The owner of the type parameters of the method, constructor, or property
/// at `member_index` of `class`, as the analysis of file `from` lists
/// `class`'s members — the `TypeId` every `TypeKind::TypeParam` standing for
/// one of them carries (`SPC-0580`, "Owners of method type parameters").
///
/// Location-keyed, so [`super::type_decl`] reads the declaration's bounds: a source
/// declaration's owner is `DeclOrigin::MethodTypeParams` and a classfile
/// declaration's is `DeclOrigin::BytecodeMethodTypeParams` on the archive
/// copy `from`'s compilation reads. Validates the member slot and kind in
/// `class`'s declaration view and derives the owner's canonical name from
/// the underlying source or bytecode declaration (mapping Kotlin JVM-projected
/// `@JvmName` methods and property accessors back to their Kotlin source
/// declaration name). Returns `None` when the class or member slot is missing
/// or is not a method, constructor, or property, or when `class` is a
/// body-local or anonymous class (which callers above `vlie-declaration-index` validate via
/// HIR and construct with [`inner_method_type_param_owner`]).
pub fn method_type_param_owner<'db>(
    db: &'db dyn Db,
    from: FileId,
    class: TypeId<'db>,
    member_index: u32,
) -> Option<TypeId<'db>> {
    method_type_param_owner_in_view(db, ClassViewKey::of_file(db, from), class, member_index)
}

/// The method, constructor, or property type-parameter owner in a declaration
/// view, including when the reader has no source file of its own. Validates
/// the slot and member kind and derives the canonical declaration name,
/// returning `None` when `class` or `member_index` cannot be validated in
/// `view`.
pub fn method_type_param_owner_in_view<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    member_index: u32,
) -> Option<TypeId<'db>> {
    fn member_owner_name(member: &vlie_item_tree::MemberItem) -> Option<&str> {
        match member {
            vlie_item_tree::MemberItem::Method(m) => Some(m.name.as_str()),
            vlie_item_tree::MemberItem::Constructor(_) => Some(vlie_item_tree::CONSTRUCTOR_NAME),
            vlie_item_tree::MemberItem::Property(p) => Some(p.name.as_str()),
            _ => None,
        }
    }
    fn top_level_owner_name(item: &Item) -> Option<&str> {
        match item {
            Item::Function(f) => Some(f.name.as_str()),
            Item::Property(p) => Some(p.name.as_str()),
            _ => None,
        }
    }
    let (origin, canonical_name): (DeclOrigin, SmolStr) = match class.origin(db) {
        DeclOrigin::Source(file) => {
            let sf = db.lookup_file(file)?;
            let class_path = &class.fqn(db).class_path;
            let view_tree = declarations_in(db, view, sf);
            match locate_class_path(view_tree, class_path) {
                Some(loc) => {
                    let view_member = crate::class_member(view_tree, &loc, member_index)?;
                    let view_name = member_owner_name(view_member)?;
                    // A projected Kotlin member's type parameters belong to
                    // the underlying Kotlin declaration, using its Kotlin
                    // location and canonical source name.
                    if view.source_view() == SourceView::Jvm && is_kotlin_source(db, sf) {
                        let kotlin = crate::declaration_resolver::jvm_projection_kotlin_decl(
                            db,
                            sf,
                            &loc,
                            member_index,
                        );
                        let source_tree = crate::declaration_resolver::source_declarations(db, sf);
                        match kotlin.member_index {
                            Some(index) => {
                                let source_member =
                                    crate::class_member(source_tree, &kotlin.loc, index)?;
                                let name = SmolStr::new(member_owner_name(source_member)?);
                                (
                                    DeclOrigin::MethodTypeParams {
                                        file,
                                        top_level: kotlin.loc.top_level,
                                        nesting: kotlin.loc.nesting,
                                        member_index: index,
                                    },
                                    name,
                                )
                            }
                            // A top-level function or property, as member 0 of
                            // its top-level item.
                            None => {
                                let source_item =
                                    source_tree.items.get(kotlin.loc.top_level as usize)?;
                                let name = SmolStr::new(top_level_owner_name(source_item)?);
                                (
                                    DeclOrigin::MethodTypeParams {
                                        file,
                                        top_level: kotlin.loc.top_level,
                                        nesting: kotlin.loc.nesting,
                                        member_index: 0,
                                    },
                                    name,
                                )
                            }
                        }
                    } else {
                        (
                            DeclOrigin::MethodTypeParams {
                                file,
                                top_level: loc.top_level,
                                nesting: loc.nesting,
                                member_index,
                            },
                            SmolStr::new(view_name),
                        )
                    }
                }
                // A Kotlin file facade in the declared view numbers its
                // members by top-level item index; each top-level function or
                // property uses `(ItemLoc::top_level(member_index), 0)`.
                None if matches!(
                    &class_path[..],
                    [name] if source_facade_name(db, sf).as_ref() == Some(name)
                ) =>
                {
                    let source_item = view_tree.items.get(member_index as usize)?;
                    let name = SmolStr::new(top_level_owner_name(source_item)?);
                    (
                        DeclOrigin::MethodTypeParams {
                            file,
                            top_level: member_index,
                            nesting: Default::default(),
                            member_index: 0,
                        },
                        name,
                    )
                }
                None => return None,
            }
        }
        DeclOrigin::Bytecode => {
            let copy = class_copy_in(db, view, class)
                .or_else(|| class_copies(db, class).first().cloned())?;
            let stub = bytecode_class_stub(db, copy.jar_index, &copy.class_path)?;
            let member = stub.members.get(member_index as usize)?;
            let name = match member.kind {
                vlie_binary_declarations::MemberKind::Method { .. }
                | vlie_binary_declarations::MemberKind::Property { .. } => member.name.clone(),
                vlie_binary_declarations::MemberKind::Constructor { .. } => {
                    SmolStr::new_static(vlie_item_tree::CONSTRUCTOR_NAME)
                }
                vlie_binary_declarations::MemberKind::Field { .. }
                | vlie_binary_declarations::MemberKind::EnumConstant => {
                    return None;
                }
            };
            (
                DeclOrigin::BytecodeMethodTypeParams {
                    jar_index: copy.jar_index,
                    class_path: copy.class_path,
                    member_index,
                },
                name,
            )
        }
        _ => return None,
    };
    Some(TypeId::new(
        db,
        origin,
        FqName::from_segments("<method-type-param>", &[canonical_name.as_str()]),
    ))
}

/// Build the `DeclOrigin::InnerMethodTypeParams` owner for a validated member
/// of a local or anonymous class. Returns `None` if `class` is not a
/// `DeclOrigin::Local` or `DeclOrigin::Anonymous` type or `canonical_name` is
/// empty. Callers above `vlie-declaration-index` validate `member_index` against HIR before
/// invoking this constructor.
pub fn inner_method_type_param_owner<'db>(
    db: &'db dyn Db,
    class: TypeId<'db>,
    member_index: u32,
    canonical_name: &str,
) -> Option<TypeId<'db>> {
    if canonical_name.is_empty() {
        return None;
    }
    let origin = match class.origin(db) {
        origin @ (DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }) => {
            DeclOrigin::InnerMethodTypeParams {
                class_origin: Box::new(origin),
                member_index,
            }
        }
        _ => return None,
    };
    Some(TypeId::new(
        db,
        origin,
        FqName::from_segments("<method-type-param>", &[canonical_name]),
    ))
}

/// [`method_type_param_owner`] for a source function known by location: a
/// method at `member_index` of the class at `loc`, or — with `loc` a
/// top-level item and `member_index` 0 — a top-level function.
pub fn source_method_type_param_owner<'db>(
    db: &'db dyn Db,
    file: FileId,
    loc: &ItemLoc,
    member_index: u32,
    method_name: &str,
) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::MethodTypeParams {
            file,
            top_level: loc.top_level,
            nesting: loc.nesting.clone(),
            member_index,
        },
        FqName::from_segments("<method-type-param>", &[method_name]),
    )
}

/// The type-parameter owner of a source typealias at its own item-tree
/// location, sharing the declaration reader used by callable signatures.
pub fn source_alias_type_param_owner<'db>(
    db: &'db dyn Db,
    file: FileId,
    loc: &ItemLoc,
    member_index: u32,
    name: &str,
) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::TypeAliasTypeParams {
            file,
            top_level: loc.top_level,
            nesting: loc.nesting.clone(),
            member_index,
        },
        FqName::from_segments("<type-alias-type-param>", &[name]),
    )
}
