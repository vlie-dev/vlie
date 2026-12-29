// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Method-signature lookup for a local class (`class Foo { ... }` declared
//! inside a method body) or an anonymous class/object-literal expression —
//! the one piece `ItemTree`'s per-file extraction can never reach, since it
//! walks declaration nodes only and never descends into a method body to
//! find a nested class. See
//! `project/specs/SPC-0720-declprovider-and-queries.md`'s "Local and
//! anonymous classes" section for the full design.

use std::sync::Arc;

use crate::{FunctionLoc, ItemLoc};
use vlie_common::FileId;
use vlie_salsa::{Db, DeclOrigin, TypeId};

/// The `TypeId` of the anonymous class at `anon_index` in the body of
/// `func`, the one identity every producer of a `DeclOrigin::Anonymous` id
/// shares.
pub fn anonymous_class_type_id<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    anon_index: u32,
) -> TypeId<'db> {
    let item_loc = func.item_loc(db);
    // The name is cosmetic for an anonymous class, which nothing names, so
    // the origin alone, `anon_index` included, makes the id unique.
    TypeId::new(
        db,
        DeclOrigin::Anonymous {
            file: func.file(db),
            top_level: item_loc.map(|loc| loc.top_level),
            nesting: item_loc.map(|loc| loc.nesting.clone()).unwrap_or_default(),
            owner: func.owner(db),
            inner: func.inner(db).into(),
            anon_index,
        },
        vlie_salsa::FqName::empty(),
    )
}

/// The function whose body declares the local or anonymous class `tid`, and
/// the class's index in that body's `local_classes` or `anonymous_classes`.
/// `None` for any other origin.
pub fn declaring_body<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Option<(FunctionLoc<'db>, u32)> {
    declaring_body_of(db, tid.origin(db))
}

/// [`declaring_body`] for a class known by its origin.
fn declaring_body_of(db: &dyn Db, origin: DeclOrigin) -> Option<(FunctionLoc<'_>, u32)> {
    let (file, top_level, nesting, owner, inner, index) = match origin {
        DeclOrigin::Local {
            file,
            top_level,
            nesting,
            owner,
            inner,
            local_index,
        } => (file, top_level, nesting, owner, inner, local_index),
        DeclOrigin::Anonymous {
            file,
            top_level,
            nesting,
            owner,
            inner,
            anon_index,
        } => (file, top_level, nesting, owner, inner, anon_index),
        _ => return None,
    };
    let func = FunctionLoc::new(
        db,
        file,
        top_level.map(|top_level| ItemLoc { top_level, nesting }),
        owner,
        (!inner.is_empty()).then_some(inner),
    );
    Some((func, index))
}

/// The canonical `TypeId` of the local or anonymous class whose origin is
/// `origin`, the one [`local_class_type_id`] or [`anonymous_class_type_id`]
/// mints for it. `None` for any other origin.
pub fn body_class_type_id<'db>(db: &'db dyn Db, origin: &DeclOrigin) -> Option<TypeId<'db>> {
    match origin {
        DeclOrigin::Anonymous { .. } => {
            Some(TypeId::new(db, origin.clone(), vlie_salsa::FqName::empty()))
        }
        DeclOrigin::Local { .. } => {
            let (func, index) = declaring_body_of(db, origin.clone())?;
            local_class_type_id(db, &crate::function_body(db, func).body, func, index)
        }
        _ => None,
    }
}

/// The local or anonymous class `func` is a member of, or `None` for a member
/// of a class the item tree declares.
pub fn inner_class_type_id<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Option<TypeId<'db>> {
    let creator = crate::declaring_function(db, func);
    match func.inner_class(db)? {
        crate::InnerClass::Anonymous(index) => Some(anonymous_class_type_id(db, creator, index)),
        crate::InnerClass::Local(index) => {
            let declaring = crate::function_body(db, creator);
            local_class_type_id(db, &declaring.body, creator, index)
        }
    }
}

/// The local or anonymous class that declares the method whose type
/// parameters `owner` owns, a `DeclOrigin::InnerMethodTypeParams`, and the
/// method's member index among the class's members (ADR-0651).
pub fn inner_method_owner_class<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
) -> Option<(TypeId<'db>, u32)> {
    let DeclOrigin::InnerMethodTypeParams {
        class_origin,
        member_index,
    } = owner.origin(db)
    else {
        return None;
    };
    Some((body_class_type_id(db, &class_origin)?, member_index))
}

/// The validated owner of the type parameters of the method, constructor, or
/// property at `member_index` of `class` as seen from file `from`.
///
/// Validates local and anonymous class members against
/// [`local_or_anon_members`] and delegates source and bytecode classes to
/// `vlie_def::method_type_param_owner_in_view`. Returns `None` when the class
/// or member slot is missing or is not a method, constructor, or property.
pub fn method_type_param_owner<'db>(
    db: &'db dyn Db,
    from: FileId,
    class: TypeId<'db>,
    member_index: u32,
) -> Option<TypeId<'db>> {
    method_type_param_owner_in_view(
        db,
        vlie_def::ClassViewKey::of_file(db, from),
        class,
        member_index,
    )
}

/// [`method_type_param_owner`] in an explicit declaration view.
pub fn method_type_param_owner_in_view<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    class: TypeId<'db>,
    member_index: u32,
) -> Option<TypeId<'db>> {
    if matches!(
        class.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        let members = local_or_anon_members(db, class)?;
        let canonical_name = match members.get(member_index as usize)? {
            vlie_def::MemberItem::Method(m) => m.name.as_str(),
            vlie_def::MemberItem::Constructor(_) => vlie_def::CONSTRUCTOR_NAME,
            vlie_def::MemberItem::Property(p) => p.name.as_str(),
            _ => return None,
        };
        return vlie_def::inner_method_type_param_owner(db, class, member_index, canonical_name);
    }
    vlie_def::method_type_param_owner_in_view(db, view, class, member_index)
}

/// The type parameters the method, constructor, or property behind `owner`, a
/// `DeclOrigin::InnerMethodTypeParams`, declares, as its declaration writes
/// them. `None` for any other owner, or when the member can't be found.
pub fn inner_method_type_params<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
) -> Option<Box<[vlie_def::TypeParam]>> {
    let (class, member_index) = inner_method_owner_class(db, owner)?;
    match local_or_anon_members(db, class)?.get(member_index as usize)? {
        vlie_def::MemberItem::Method(f) => Some(f.type_params.clone()),
        vlie_def::MemberItem::Constructor(c) => Some(c.type_params.clone()),
        vlie_def::MemberItem::Property(p) => Some(p.type_params.clone()),
        _ => None,
    }
}

/// The class `func` is a method, constructor, or property of, when that class
/// is declared inside a body, and the member's index among the class's members
/// as [`local_or_anon_members`] lists them: the key of the owner of its type
/// parameters (`vlie_def::method_type_param_owner`).
///
/// A body names the member by its position among the class's method and
/// constructor declarations (`InnerMember::Method`) or property declarations
/// (`InnerMember::Property` / `InnerMember::Accessor`), while the member list
/// uses the collector's order, which appends synthesized members after the
/// declared ones. The member is matched as the same-numbered declaration of
/// its name and kind, which both lists keep in document order.
pub fn inner_method_member<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Option<(TypeId<'db>, u32)> {
    let step = func.inner_step(db)?;
    let parent = func.parent(db);
    let body = &crate::function_body(db, parent).body;
    let class = match step.class {
        crate::InnerClass::Anonymous(index) => anonymous_class_type_id(db, parent, index),
        crate::InnerClass::Local(index) => local_class_type_id(db, body, parent, index)?,
    };
    let members = local_or_anon_members(db, class)?;
    match step.member {
        crate::InnerMember::Method(method_index) => {
            let target = crate::inner_method_info(body, step.class, method_index)?;
            let ordinal = (0..method_index)
                .filter_map(|i| crate::inner_method_info(body, step.class, i))
                .filter(|info| {
                    info.name == target.name && info.is_constructor() == target.is_constructor()
                })
                .count();
            // A Kotlin class lists its primary constructor, which has no body of
            // its own, before the ones its body declares.
            let primary = target.cst_ptr.kind == vlie_common::SyntaxKind::KT_SECONDARY_CONSTRUCTOR
                && matches!(members.first(), Some(vlie_def::MemberItem::Constructor(_)))
                && has_primary_constructor(db, class);
            let member_index = members
                .iter()
                .enumerate()
                .filter(|(_, member)| match member {
                    vlie_def::MemberItem::Method(f) => {
                        !target.is_constructor() && f.name.as_str() == target.name.as_str()
                    }
                    vlie_def::MemberItem::Constructor(_) => target.is_constructor(),
                    _ => false,
                })
                .nth(ordinal + usize::from(primary))?
                .0;
            Some((class, member_index as u32))
        }
        crate::InnerMember::Property(prop_index)
        | crate::InnerMember::Accessor {
            property: prop_index,
            ..
        } => {
            let (_, bodies) = crate::lower::inner_class_members(body, step.class)?;
            let target = bodies.properties.get(prop_index as usize)?;
            let ordinal = bodies.properties[..prop_index as usize]
                .iter()
                .filter(|info| info.name == target.name)
                .count();
            let primary_props = primary_constructor_property_count(db, class, target.name.as_str());
            let member_index = members
                .iter()
                .enumerate()
                .filter(|(_, member)| {
                    matches!(
                        member,
                        vlie_def::MemberItem::Property(p) if p.name.as_str() == target.name.as_str()
                    )
                })
                .nth(ordinal + primary_props)?
                .0;
            Some((class, member_index as u32))
        }
        _ => None,
    }
}

/// How many primary-constructor `val`/`var` properties named `name` a Kotlin
/// local class declares ahead of its body properties, using the collector's
/// own typed-AST and normalized-name extraction.
fn primary_constructor_property_count<'db>(db: &'db dyn Db, tid: TypeId<'db>, name: &str) -> usize {
    let DeclOrigin::Local { .. } = tid.origin(db) else {
        return 0;
    };
    let Some((func, index)) = declaring_body(db, tid) else {
        return 0;
    };
    let body = crate::function_body(db, func);
    let Some(info) = body.body.local_classes.get(index as usize) else {
        return 0;
    };
    let Some(file) = db.lookup_file(func.file(db)) else {
        return 0;
    };
    let root = vlie_parser::queries::full_cst(db, file).cst();
    let Some(node) = info.declaration_site.to_node(&root) else {
        return 0;
    };
    vlie_def::kotlin_primary_constructor_property_names(&node)
        .into_iter()
        .filter(|prop_name| prop_name.as_str() == name)
        .count()
}

/// The body of the method at `member_index` of the local or anonymous class
/// `class`, as [`local_or_anon_members`] lists it: the inverse of
/// [`inner_method_member`]. `None` for a member that is no method, or a class
/// declared elsewhere.
pub fn inner_member_function<'db>(
    db: &'db dyn Db,
    class: TypeId<'db>,
    member_index: u32,
) -> Option<FunctionLoc<'db>> {
    let (creator, index) = declaring_body(db, class)?;
    let inner = match class.origin(db) {
        DeclOrigin::Local { .. } => crate::InnerClass::Local(index),
        DeclOrigin::Anonymous { .. } => crate::InnerClass::Anonymous(index),
        _ => return None,
    };
    let members = local_or_anon_members(db, class)?;
    let vlie_def::MemberItem::Method(target) = members.get(member_index as usize)? else {
        return None;
    };
    // Both lists keep the declarations of one name in document order.
    let ordinal = members[..member_index as usize]
        .iter()
        .filter(|member| matches!(member, vlie_def::MemberItem::Method(f) if f.name == target.name))
        .count();
    let body = &crate::function_body(db, creator).body;
    let (method_index, _) = (0..)
        .map_while(|i| crate::inner_method_info(body, inner, i).map(|info| (i, info)))
        .filter(|(_, info)| !info.is_constructor() && info.name.as_str() == target.name.as_str())
        .nth(ordinal)?;
    Some(creator.child(
        db,
        crate::InnerStep {
            class: inner,
            member: crate::InnerMember::Method(method_index),
        },
    ))
}

/// Whether the declaration of the Kotlin local class `tid` writes a primary
/// constructor.
fn has_primary_constructor<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> bool {
    let Some((func, index)) = declaring_body(db, tid) else {
        return false;
    };
    let body = crate::function_body(db, func);
    let Some(info) = body.body.local_classes.get(index as usize) else {
        return false;
    };
    db.lookup_file(func.file(db)).is_some_and(|file| {
        let root = vlie_parser::queries::full_cst(db, file).cst();
        info.declaration_site.to_node(&root).is_some_and(|node| {
            node.children()
                .any(|c| c.kind() == vlie_common::SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
        })
    })
}

/// The syntax node for one of `tid`'s own declared methods, matched by
/// simple name — `None` if `tid` is not a `DeclOrigin::Local`/`Anonymous`
/// type, or it declares no method of that name itself (an *inherited*
/// method still resolves normally through the real supertype's own
/// `DeclProvider`; this is only ever consulted for a member `tid` declares
/// directly).
fn method_node<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    method_name: &str,
) -> Option<(FileId, vlie_parser::SyntaxNode, vlie_common::Language)> {
    let (func, index) = declaring_body(db, tid)?;
    let file = func.file(db);
    let bwsm = crate::function_body(db, func);
    let methods = match tid.origin(db) {
        DeclOrigin::Local { .. } => &bwsm.body.local_classes.get(index as usize)?.methods,
        _ => &bwsm.body.anonymous_classes.get(index as usize)?.methods,
    };
    let cst_ptr = methods
        .iter()
        .find(|m| m.name.as_str() == method_name && !m.is_constructor())?
        .cst_ptr
        .clone();
    let sf = db.lookup_file(file)?;
    let language = sf.language(db);
    let parsed = vlie_parser::queries::full_cst(db, sf);
    let root = parsed.cst();
    let node = cst_ptr.to_node(&root)?;
    Some((file, node, language))
}

/// The members a local or anonymous class declares, in the order its member
/// indexes count them: a local class's as the item tree reads its
/// declaration, an anonymous class's as it reads a Java class body, one
/// member per field variable, or a Kotlin object body. `None` for any other
/// origin, or when the declaration can't be found.
pub fn local_or_anon_members<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
) -> Option<Box<[vlie_def::MemberItem]>> {
    match tid.origin(db) {
        DeclOrigin::Local { .. } => Some(local_class_item(db, tid)?.members),
        DeclOrigin::Anonymous { .. } => anonymous_class_members(db, tid),
        _ => None,
    }
}

/// The members of the anonymous class `tid`, read from the class body of the
/// Java creation or Kotlin object expression that declares it.
fn anonymous_class_members<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
) -> Option<Box<[vlie_def::MemberItem]>> {
    let (func, index) = declaring_body(db, tid)?;
    let file = func.file(db);
    let sf = db.lookup_file(file)?;
    let bwsm = crate::function_body(db, func);
    let site = bwsm
        .body
        .anonymous_classes
        .get(index as usize)?
        .declaration_site
        .clone()?;
    let root = vlie_parser::queries::full_cst(db, sf).cst();
    let creation = site.to_node(&root)?;
    // The creation's own class body, a child of it: a class body among its
    // arguments, `new A(new B() {}) {}`, is another creation's.
    match sf.language(db) {
        vlie_common::Language::Java => {
            let body = creation
                .children()
                .find(|n| n.kind() == vlie_common::SyntaxKind::CLASS_BODY)?;
            let mut members = vlie_def::java_anonymous_class_members(file, &body);
            vlie_def::normalize_java_member_declarations(db, sf, &mut members);
            Some(members)
        }
        vlie_common::Language::Kotlin | vlie_common::Language::KotlinScript => {
            let body = creation
                .children()
                .find(|n| n.kind() == vlie_common::SyntaxKind::KT_CLASS_BODY)?;
            Some(vlie_def::kotlin_object_literal_members(file, &body))
        }
        _ => None,
    }
}

/// The method at `member_index` of a local or anonymous class, as name
/// resolution reports it (see [`local_or_anon_members`]). One of several
/// overloads of a name is found this way, where
/// [`local_or_anon_method_item`] finds the first by name.
pub fn local_or_anon_member_method<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    member_index: u32,
) -> Option<vlie_def::FunctionItem> {
    match local_or_anon_members(db, tid)?.get(member_index as usize)? {
        vlie_def::MemberItem::Method(f) => Some(f.clone()),
        _ => None,
    }
}

/// The field at `member_index` of a local or anonymous class, as name
/// resolution reports it (see [`local_or_anon_members`]).
pub fn local_or_anon_member_field<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    member_index: u32,
) -> Option<vlie_def::FieldItem> {
    match local_or_anon_members(db, tid)?.get(member_index as usize)? {
        vlie_def::MemberItem::Field(f) => Some(f.clone()),
        _ => None,
    }
}

/// The methods a local or anonymous class declares, each with the member
/// index [`local_or_anon_member_method`] reads it by, in declaration order.
/// `None` for any other origin, or when the declaration can't be found.
pub fn local_or_anon_methods<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
) -> Option<Vec<(u32, vlie_def::FunctionItem)>> {
    Some(
        local_or_anon_members(db, tid)?
            .iter()
            .enumerate()
            .filter_map(|(i, m)| match m {
                vlie_def::MemberItem::Method(f) => Some((i as u32, f.clone())),
                _ => None,
            })
            .collect(),
    )
}

/// The source-declared methods of a local or anonymous class, each with the
/// member index [`local_or_anon_member_method`] reads it by, in declaration
/// order. For a `Local` type, implicit synthesized members (such as an enum's
/// `values()`/`valueOf(String)` or a record's implicit component accessors)
/// reuse the declaring type's own `ast_id` and are excluded so the returned
/// list aligns one-for-one with the body's CST `METHOD_DECL` nodes. `None`
/// for any other origin, or when the declaration can't be found.
pub fn local_or_anon_declared_methods<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
) -> Option<Vec<(u32, vlie_def::FunctionItem)>> {
    let implicit_ast_id = match tid.origin(db) {
        DeclOrigin::Local { .. } => Some(local_class_item(db, tid)?.ast_id),
        DeclOrigin::Anonymous { .. } => None,
        _ => return None,
    };
    Some(
        local_or_anon_methods(db, tid)?
            .into_iter()
            .filter(|(_, f)| Some(f.ast_id) != implicit_ast_id)
            .collect(),
    )
}

/// A local class's own declared method, resolved from its `CstPtr` on
/// demand — mirrors what `ItemTree`-based lookup gives every other
/// `DeclOrigin` for free. `db.lookup_file`/`full_cst` are already
/// Salsa-tracked and memoized, so repeated lookups for the same file are
/// cheap; this function itself is a plain helper, not its own query.
pub fn local_or_anon_method_item<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    method_name: &str,
) -> Option<vlie_def::FunctionItem> {
    // A `DeclOrigin::Local` class is re-extracted whole, the same way
    // `local_field_type_ref` does. The `CstPtr`-per-method path below can
    // only see members with a `METHOD_DECL` node, which misses everything
    // the item-tree collector *synthesizes*: a record's component
    // accessors and canonical constructor, an enum's `values()`/`valueOf()`.
    // `class_item_from_node` runs that same collector, so those arrive for
    // free — along with real parameter types, where the `CstPtr` path could
    // only compare arity.
    //
    // `DeclOrigin::Anonymous` stays on the `CstPtr` path: an anonymous
    // class has no `CLASS_DECL` for `collect_class` to walk, so extracting
    // it needs `collect_class_body` against its `CLASS_BODY` instead —
    // separate work, tracked in the declarations spec.
    if matches!(tid.origin(db), DeclOrigin::Local { .. })
        && let Some(item) = local_class_item(db, tid)
        && let Some(found) = item.members.iter().find_map(|m| match m {
            vlie_def::MemberItem::Method(f) if f.name.as_str() == method_name => Some(f.clone()),
            _ => None,
        })
    {
        return Some(found);
    }
    let (file, node, language) = method_node(db, tid, method_name)?;
    let mut member =
        vlie_def::MemberItem::Method(vlie_def::method_item_from_node(file, &node, language)?);
    vlie_def::normalize_java_member_declarations(
        db,
        db.lookup_file(file)?,
        std::slice::from_mut(&mut member),
    );
    match member {
        vlie_def::MemberItem::Method(method) => Some(method),
        _ => None,
    }
}

/// The whole `ClassItem` for a `DeclOrigin::Local` type, re-extracted from
/// its `declaration_site` with the ordinary item-tree collector — so it
/// carries synthesized members (record accessors, enum `values()`) and real
/// parameter types, not just what has a `METHOD_DECL` node.
pub fn local_class_item<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Option<vlie_def::ClassItem> {
    if !matches!(tid.origin(db), DeclOrigin::Local { .. }) {
        return None;
    }
    let (func, local_index) = declaring_body(db, tid)?;
    let file = func.file(db);
    let bwsm = crate::function_body(db, func);
    let info = bwsm.body.local_classes.get(local_index as usize)?;
    let sf = db.lookup_file(file)?;
    let language = sf.language(db);
    let parsed = vlie_parser::queries::full_cst(db, sf);
    let root = parsed.cst();
    let node = info.declaration_site.to_node(&root)?;
    let mut class = vlie_def::class_item_from_node(file, &node, language)?;
    vlie_def::normalize_java_class_declaration(db, sf, &mut class);
    Some(class)
}

/// The canonical `TypeId` for the local class at `local_index` in `body`,
/// the body of `func`.
///
/// Every producer of a `DeclOrigin::Local` id must go through this: a
/// `TypeId` is interned on `(origin, fqn)`, so two call sites that agree on
/// the origin but disagree on the `FqName` mint *different* types, and
/// `new Foo()` would then not be a subtype of what `Foo`-as-supertype
/// resolved to. The name is qualified by the enclosing local classes
/// (`Outer.Inner`) so a member type prints and compares as source names it.
pub fn local_class_type_id<'db>(
    db: &'db dyn Db,
    body: &crate::Body<'db>,
    func: FunctionLoc<'db>,
    local_index: u32,
) -> Option<TypeId<'db>> {
    let item_loc = func.item_loc(db);
    let mut segments: Vec<&str> = Vec::new();
    let mut cursor = Some(local_index);
    while let Some(i) = cursor {
        let info = body.local_classes.get(i as usize)?;
        segments.push(info.name.as_str());
        cursor = info.parent_local_index;
    }
    segments.reverse();
    Some(TypeId::new(
        db,
        DeclOrigin::Local {
            file: func.file(db),
            top_level: item_loc.map(|loc| loc.top_level),
            nesting: item_loc.map(|loc| loc.nesting.clone()).unwrap_or_default(),
            owner: func.owner(db),
            inner: func.inner(db).into(),
            local_index,
        },
        vlie_salsa::FqName::from_segments("", &segments),
    ))
}

/// The index in `body.local_classes` of the member type named `name`
/// declared directly by the local class at `parent_index`, if any.
///
/// JLS §8.1.3 scopes a member type to its owner's body, so this is the only
/// way it should ever be found by simple name — a flat scan over
/// `local_classes` would also reach it from the enclosing method, where it
/// is not in scope.
fn local_member_type_index(body: &crate::Body<'_>, parent_index: u32, name: &str) -> Option<u32> {
    body.local_classes
        .iter()
        .position(|lc| lc.parent_local_index == Some(parent_index) && lc.name.as_str() == name)
        .map(|i| i as u32)
}

/// The index in `body.local_classes` of the member type named `name` that
/// the anonymous class at `anon_index` declares, if any. Like
/// [`local_member_type_index`], the only way such a type is found by simple
/// name: it is in scope within that anonymous class's body alone.
fn anonymous_member_type_index(body: &crate::Body<'_>, anon_index: u32, name: &str) -> Option<u32> {
    body.local_classes
        .iter()
        .position(|lc| lc.parent_anonymous_index == Some(anon_index) && lc.name.as_str() == name)
        .map(|i| i as u32)
}

/// The member type named `name` that the local or anonymous class `owner`
/// declares, the type a simple name in `owner`'s body or in one of its
/// members' signatures names (JLS 6.3, 8.5). `None` for any other origin.
pub fn local_or_anon_member_type<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    let (func, index) = declaring_body(db, owner)?;
    let body = &crate::function_body(db, func).body;
    let member = match owner.origin(db) {
        DeclOrigin::Local { .. } => local_member_type_index(body, index, name)?,
        DeclOrigin::Anonymous { .. } => anonymous_member_type_index(body, index, name)?,
        _ => return None,
    };
    local_class_type_id(db, body, func, member)
}

/// The type parameters the class `tid` declares (JLS 8.1.2), the list every
/// reader of a class's own type parameters asks for. A local class's are on
/// its record in the declaring body, which `vlie_def::type_decl` can't read;
/// an anonymous class declares none (JLS 15.9.5); any other class's come
/// from its declaration, a library class's from the copy `view` reads
/// (ADR-0620). The owner of a local or anonymous class method's type
/// parameters lists that method's (ADR-0651).
pub fn class_type_params<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Arc<[vlie_def::TypeParamDecl]> {
    if matches!(tid.origin(db), DeclOrigin::InnerMethodTypeParams { .. }) {
        return inner_method_type_params(db, tid)
            .map(|tps| {
                tps.iter()
                    .map(|tp| vlie_def::TypeParamDecl {
                        name: tp.name.clone(),
                        bounds: tp.bounds.clone(),
                        variance: tp.variance,
                        is_reified: tp.is_reified,
                    })
                    .collect()
            })
            .unwrap_or_else(|| Arc::from([]));
    }
    if !matches!(tid.origin(db), DeclOrigin::Local { .. }) {
        return vlie_def::type_decl_in(db, view, tid).type_params(db);
    }
    declaring_body(db, tid)
        .and_then(|(func, index)| {
            let body = &crate::function_body(db, func).body;
            let info = body.local_classes.get(index as usize)?;
            Some(
                info.type_params
                    .iter()
                    .map(|tp| vlie_def::TypeParamDecl {
                        name: tp.name.clone(),
                        bounds: tp.bounds.clone(),
                        variance: tp.variance,
                        is_reified: tp.is_reified,
                    })
                    .collect(),
            )
        })
        .unwrap_or_else(|| Arc::from([]))
}

/// Whether `tid` is a `DeclOrigin::Local`/`Anonymous` type at all — used to
/// route a call/field lookup into this module instead of the ordinary
/// `ItemTree`-based path, before knowing whether the specific member being
/// looked up actually exists.
pub fn is_local_or_anonymous<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> bool {
    matches!(
        tid.origin_ref(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    )
}

/// Whether the local or anonymous class `tid` is an inner class (JLS 8.1.3),
/// which the declaration provider can't say of a class declared in a body:
/// an anonymous class and a local class are, and so is a member class of
/// one unless it is declared `static` or is a member of an interface; an
/// interface, enum or record is never one. `false` for any other origin.
pub fn is_inner_body_class<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> bool {
    match tid.origin(db) {
        DeclOrigin::Anonymous { .. } => true,
        DeclOrigin::Local { .. } => {
            let Some(item) = local_class_item(db, tid) else {
                return false;
            };
            if item.kind != vlie_def::ClassKind::Class
                || item.modifiers.contains(vlie_def::Modifiers::STATIC)
            {
                return false;
            }
            let Some((func, index)) = declaring_body(db, tid) else {
                return false;
            };
            let bwsm = crate::function_body(db, func);
            let parent = bwsm
                .body
                .local_classes
                .get(index as usize)
                .and_then(|info| info.parent_local_index);
            !parent
                .and_then(|p| local_class_type_id(db, &bwsm.body, func, p))
                .and_then(|p| local_class_item(db, p))
                .is_some_and(|p| {
                    matches!(
                        p.kind,
                        vlie_def::ClassKind::Interface | vlie_def::ClassKind::AnnotationDecl
                    )
                })
        }
        _ => false,
    }
}

/// A named local class's own declared field or property, matched by simple
/// name and resolved from its `CstPtr` on demand — the field-lookup
/// counterpart of [`local_or_anon_method_item`]. `None` if `tid` is not a
/// `DeclOrigin::Local` type, or it declares no field of that name itself (an
/// *inherited* field still resolves normally through the real supertype's
/// own `DeclProvider`).
///
/// Java only: unlike a method, whose own declaration node
/// (`AnonMethodInfo::cst_ptr`) is recorded directly, a local class's *other*
/// members were never captured at lowering time at all — `LocalClassInfo`
/// only ever stored its own `methods`. Re-extracting the whole class
/// (`vlie_def::class_item_from_node`) from `declaration_site` — the one CST
/// pointer that *is* stored — answers this without needing to add field data
/// to `LocalClassInfo` for a case this rare. A local class with a JDK
/// generic-typed field (mockito's own `class WithSpy { @Spy List<String>
/// list; }`, declared inside a test method to hold a `@Spy` under test)
/// otherwise had no member data at all: `type_decl` fell through its final
/// `else` for any origin it has no arm for, returning an empty synthetic
/// decl, so every field access on a local class typed as bare `Object` and
/// every further member call off it reported unresolved (J06005).
pub fn local_field_type_ref<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    field_name: &str,
) -> Option<vlie_def::TypeRef> {
    let class_item = local_class_item(db, tid)?;
    class_item.members.iter().find_map(|m| match m {
        vlie_def::MemberItem::Field(f) if f.name.as_str() == field_name => Some(f.type_ref.clone()),
        vlie_def::MemberItem::Property(p) if p.name.as_str() == field_name => p.type_ref.clone(),
        _ => None,
    })
}
