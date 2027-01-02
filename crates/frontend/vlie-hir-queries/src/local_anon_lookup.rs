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
use vlie_core::FileId;
use vlie_salsa::{Db, DeclOrigin, TypeId};

pub use vlie_hir_model::anonymous_class_type_id;

/// The function whose body declares the local or anonymous class `tid`, and
/// the class's index in that body's `local_classes` or `anonymous_classes`.
/// `None` for any other origin.
pub fn declaring_body<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Option<(FunctionLoc<'db>, u32)> {
    declaring_body_of(db, tid.origin_ref(db))
}

/// [`declaring_body`] for a class known by its origin.
fn declaring_body_of<'db>(db: &'db dyn Db, origin: &DeclOrigin) -> Option<(FunctionLoc<'db>, u32)> {
    let (file, top_level, nesting, owner, inner, index) = match origin {
        DeclOrigin::Local {
            file,
            top_level,
            nesting,
            owner,
            inner,
            local_index,
        } => (*file, *top_level, nesting, *owner, inner, *local_index),
        DeclOrigin::Anonymous {
            file,
            top_level,
            nesting,
            owner,
            inner,
            anon_index,
        } => (*file, *top_level, nesting, *owner, inner, *anon_index),
        _ => return None,
    };
    let func = FunctionLoc::new(
        db,
        file,
        top_level.map(|top_level| ItemLoc {
            top_level,
            nesting: nesting.clone(),
        }),
        owner,
        (!inner.is_empty()).then(|| inner.clone()),
    );
    Some((func, index))
}

/// The canonical `TypeId` of the local or anonymous class whose origin is
/// `origin`, the one [`local_class_type_id`] or [`anonymous_class_type_id`]
/// mints for it. `None` for any other origin.
fn body_class_type_id<'db>(db: &'db dyn Db, origin: &DeclOrigin) -> Option<TypeId<'db>> {
    match origin {
        DeclOrigin::Anonymous { .. } => {
            Some(TypeId::new(db, origin.clone(), vlie_salsa::FqName::empty()))
        }
        DeclOrigin::Local { .. } => {
            let (func, index) = declaring_body_of(db, origin)?;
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
    } = owner.origin_ref(db)
    else {
        return None;
    };
    Some((body_class_type_id(db, class_origin)?, *member_index))
}

/// The validated owner of the type parameters of the method, constructor, or
/// property at `member_index` of `class` as seen from file `from`.
///
/// Validates local and anonymous class members against
/// [`local_or_anon_members`] and delegates source and bytecode classes to
/// `vlie_declaration_index::method_type_param_owner_in_view`. Returns `None` when the class
/// or member slot is missing or is not a method, constructor, or property.
pub fn method_type_param_owner<'db>(
    db: &'db dyn Db,
    from: FileId,
    class: TypeId<'db>,
    member_index: u32,
) -> Option<TypeId<'db>> {
    method_type_param_owner_in_view(
        db,
        vlie_declaration_index::ClassViewKey::of_file(db, from),
        class,
        member_index,
    )
}

/// [`method_type_param_owner`] in an explicit declaration view.
pub fn method_type_param_owner_in_view<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    class: TypeId<'db>,
    member_index: u32,
) -> Option<TypeId<'db>> {
    if matches!(
        class.origin_ref(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        let members = local_or_anon_members(db, class)?;
        let canonical_name = match members.get(member_index as usize)? {
            vlie_item_tree::MemberItem::Method(m) => m.name.as_str(),
            vlie_item_tree::MemberItem::Constructor(_) => vlie_item_tree::CONSTRUCTOR_NAME,
            vlie_item_tree::MemberItem::Property(p) => p.name.as_str(),
            _ => return None,
        };
        return vlie_declaration_index::inner_method_type_param_owner(
            db,
            class,
            member_index,
            canonical_name,
        );
    }
    vlie_declaration_index::method_type_param_owner_in_view(db, view, class, member_index)
}

/// The type parameters the method, constructor, or property behind `owner`, a
/// `DeclOrigin::InnerMethodTypeParams`, declares, as its declaration writes
/// them. `None` for any other owner, or when the member can't be found.
pub fn inner_method_type_params<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
) -> Option<Box<[vlie_item_tree::TypeParam]>> {
    let (class, member_index) = inner_method_owner_class(db, owner)?;
    match local_or_anon_members(db, class)?.get(member_index as usize)? {
        vlie_item_tree::MemberItem::Method(f) => Some(f.type_params.clone()),
        vlie_item_tree::MemberItem::Constructor(c) => Some(c.type_params.clone()),
        vlie_item_tree::MemberItem::Property(p) => Some(p.type_params.clone()),
        _ => None,
    }
}

/// The class `func` is a method, constructor, or property of, when that class
/// is declared inside a body, and the member's index among the class's members
/// as [`local_or_anon_members`] lists them: the key of the owner of its type
/// parameters (`vlie_declaration_index::method_type_param_owner`).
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
            let primary = target.cst_ptr.kind
                == vlie_syntax_kind::SyntaxKind::KT_SECONDARY_CONSTRUCTOR
                && matches!(
                    members.first(),
                    Some(vlie_item_tree::MemberItem::Constructor(_))
                )
                && has_primary_constructor(db, class);
            let member_index = members
                .iter()
                .enumerate()
                .filter(|(_, member)| match member {
                    vlie_item_tree::MemberItem::Method(f) => {
                        !target.is_constructor() && f.name.as_str() == target.name.as_str()
                    }
                    vlie_item_tree::MemberItem::Constructor(_) => target.is_constructor(),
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
                        vlie_item_tree::MemberItem::Property(p) if p.name.as_str() == target.name.as_str()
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
    let DeclOrigin::Local { .. } = tid.origin_ref(db) else {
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
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let Some(node) = info
        .declaration_site
        .node_in_file(&root, crate::body_base_offset(db, func))
    else {
        return 0;
    };
    vlie_item_tree::kotlin_primary_constructor_property_names(&node)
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
    let inner = match class.origin_ref(db) {
        DeclOrigin::Local { .. } => crate::InnerClass::Local(index),
        DeclOrigin::Anonymous { .. } => crate::InnerClass::Anonymous(index),
        _ => return None,
    };
    let members = local_or_anon_members(db, class)?;
    let vlie_item_tree::MemberItem::Method(target) = members.get(member_index as usize)? else {
        return None;
    };
    // Both lists keep the declarations of one name in document order.
    let ordinal = members[..member_index as usize]
        .iter()
        .filter(|member| matches!(member, vlie_item_tree::MemberItem::Method(f) if f.name == target.name))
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
        let root = vlie_parse_queries::queries::full_cst(db, file).cst();
        info.declaration_site
            .node_in_file(&root, crate::body_base_offset(db, func))
            .is_some_and(|node| {
                node.children()
                    .any(|c| c.kind() == vlie_syntax_kind::SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
            })
    })
}

/// The members a local or anonymous class declares, in the order its member
/// indexes count them: a local class's as the item tree reads its
/// declaration, an anonymous class's as it reads a Java class body, one
/// member per field variable, or a Kotlin object body. `None` for any other
/// origin, or when the declaration can't be found.
pub fn local_or_anon_members<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
) -> Option<Box<[vlie_item_tree::MemberItem]>> {
    match tid.origin_ref(db) {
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
) -> Option<Box<[vlie_item_tree::MemberItem]>> {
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
    let root = vlie_parse_queries::queries::full_cst(db, sf).cst();
    let creation = site.node_in_file(&root, crate::body_base_offset(db, func))?;
    // The creation's own class body, a child of it: a class body among its
    // arguments, `new A(new B() {}) {}`, is another creation's.
    match sf.language(db) {
        vlie_core::Language::Java => {
            let body = creation
                .children()
                .find(|n| n.kind() == vlie_syntax_kind::SyntaxKind::CLASS_BODY)?;
            let mut members = vlie_item_tree::java_anonymous_class_members(file, &body);
            vlie_declaration_index::normalize_java_member_declarations(db, sf, &mut members);
            Some(members)
        }
        vlie_core::Language::Kotlin | vlie_core::Language::KotlinScript => {
            let body = creation
                .children()
                .find(|n| n.kind() == vlie_syntax_kind::SyntaxKind::KT_CLASS_BODY)?;
            Some(vlie_item_tree::kotlin_object_literal_members(file, &body))
        }
        _ => None,
    }
}

/// The method at `member_index` of a local or anonymous class, as name
/// resolution reports it (see [`local_or_anon_members`]).
pub fn local_or_anon_member_method<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    member_index: u32,
) -> Option<vlie_item_tree::FunctionItem> {
    match local_or_anon_members(db, tid)?.get(member_index as usize)? {
        vlie_item_tree::MemberItem::Method(f) => Some(f.clone()),
        _ => None,
    }
}

/// The field at `member_index` of a local or anonymous class, as name
/// resolution reports it (see [`local_or_anon_members`]).
pub fn local_or_anon_member_field<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    member_index: u32,
) -> Option<vlie_item_tree::FieldItem> {
    match local_or_anon_members(db, tid)?.get(member_index as usize)? {
        vlie_item_tree::MemberItem::Field(f) => Some(f.clone()),
        _ => None,
    }
}

/// The methods a local or anonymous class declares, each with the member
/// index [`local_or_anon_member_method`] reads it by, in declaration order.
/// `None` for any other origin, or when the declaration can't be found.
pub fn local_or_anon_methods<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
) -> Option<Vec<(u32, vlie_item_tree::FunctionItem)>> {
    Some(
        local_or_anon_members(db, tid)?
            .iter()
            .enumerate()
            .filter_map(|(i, m)| match m {
                vlie_item_tree::MemberItem::Method(f) => Some((i as u32, f.clone())),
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
) -> Option<Vec<(u32, vlie_item_tree::FunctionItem)>> {
    let (members, implicit_ast_id) = match tid.origin_ref(db) {
        DeclOrigin::Local { .. } => {
            let item = local_class_item(db, tid)?;
            (item.members, Some(item.ast_id))
        }
        DeclOrigin::Anonymous { .. } => (anonymous_class_members(db, tid)?, None),
        _ => return None,
    };
    Some(
        members
            .iter()
            .enumerate()
            .filter_map(|(i, m)| match m {
                vlie_item_tree::MemberItem::Method(f) if Some(f.ast_id) != implicit_ast_id => {
                    Some((i as u32, f.clone()))
                }
                _ => None,
            })
            .collect(),
    )
}

/// The whole `ClassItem` for a `DeclOrigin::Local` type, re-extracted from
/// its `declaration_site` with the ordinary item-tree collector — so it
/// carries synthesized members (record accessors, enum `values()`) and real
/// parameter types, not just what has a `METHOD_DECL` node.
pub fn local_class_item<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
) -> Option<vlie_item_tree::ClassItem> {
    if !matches!(tid.origin_ref(db), DeclOrigin::Local { .. }) {
        return None;
    }
    let (func, local_index) = declaring_body(db, tid)?;
    let file = func.file(db);
    let bwsm = crate::function_body(db, func);
    let info = bwsm.body.local_classes.get(local_index as usize)?;
    let sf = db.lookup_file(file)?;
    let language = sf.language(db);
    let parsed = vlie_parse_queries::queries::full_cst(db, sf);
    let root = parsed.cst();
    let node = info
        .declaration_site
        .node_in_file(&root, crate::body_base_offset(db, func))?;
    let mut class = vlie_item_tree::class_item_from_node(file, &node, language)?;
    vlie_declaration_index::normalize_java_class_declaration(db, sf, &mut class);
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
        if segments.len() >= body.local_classes.len() {
            return None;
        }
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
    let member = match owner.origin_ref(db) {
        DeclOrigin::Local { .. } => local_member_type_index(body, index, name)?,
        DeclOrigin::Anonymous { .. } => anonymous_member_type_index(body, index, name)?,
        _ => return None,
    };
    local_class_type_id(db, body, func, member)
}

/// The function literal of the local Kotlin function `binding` names.
pub fn local_function<'db>(
    body: &crate::BodyWithSourceMap<'db>,
    binding: crate::BindingId<'db>,
) -> Option<crate::ExprId<'db>> {
    let &stmt = body.body.local_declarations.get(binding)?;
    let crate::Stmt::Let {
        initializer: Some(value),
        ..
    } = &body.body.stmts[stmt]
    else {
        return None;
    };
    body.source_map
        .is_kotlin_local_function(binding)
        .then_some(*value)
}

/// The canonical owner of a local function's own type parameters.
pub fn local_function_type_param_owner<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    binding: crate::BindingId<'db>,
) -> Option<TypeId<'db>> {
    let body = crate::function_body(db, func);
    let expr = local_function(&body, binding)?;
    let crate::Expr::Lambda {
        signature: Some(signature),
        ..
    } = &body.body.exprs[expr]
    else {
        return None;
    };
    if signature.type_params.is_empty() {
        return None;
    }
    let loc = func.item_loc(db);
    Some(TypeId::new(
        db,
        DeclOrigin::LocalFunctionTypeParams {
            file: func.file(db),
            top_level: loc.map(|loc| loc.top_level),
            nesting: loc.map(|loc| loc.nesting.clone()).unwrap_or_default(),
            owner: func.owner(db),
            inner: func.inner(db).into(),
            binding: binding.into_raw().into_u32(),
        },
        vlie_salsa::FqName::from_segments(
            "<local-function-type-param>",
            &[body.body.bindings[binding].name.as_str()],
        ),
    ))
}

/// Read the declaration and signature of a type-parameter owner belonging to
/// a local Kotlin function. The address identifies the binding in its actual
/// declaring body, including a body nested inside a local class.
pub fn local_function_type_params<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
) -> Option<(
    FunctionLoc<'db>,
    crate::BindingId<'db>,
    Box<[vlie_item_tree::TypeParam]>,
)> {
    let DeclOrigin::LocalFunctionTypeParams {
        file,
        top_level,
        nesting,
        owner,
        inner,
        binding,
    } = owner.origin_ref(db)
    else {
        return None;
    };
    let func = FunctionLoc::new(
        db,
        *file,
        top_level.map(|top_level| ItemLoc {
            top_level,
            nesting: nesting.clone(),
        }),
        *owner,
        (!inner.is_empty()).then(|| inner.clone()),
    );
    let binding = crate::BindingId::from_raw(la_arena::RawIdx::from_u32(*binding));
    let body = crate::function_body(db, func);
    let expr = local_function(&body, binding)?;
    let crate::Expr::Lambda {
        signature: Some(signature),
        ..
    } = &body.body.exprs[expr]
    else {
        return None;
    };
    Some((func, binding, signature.type_params.clone()))
}

/// The generic local functions in this body enclosing a source site,
/// innermost first. Resolve the pointer in the current CST and find the
/// corresponding HIR bindings. Other bodies have separate scope frames.
pub fn local_function_type_param_frames<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    site: &crate::CstPtr,
) -> Vec<(TypeId<'db>, Box<[vlie_item_tree::TypeParam]>)> {
    let Some(file) = db.lookup_file(func.file(db)) else {
        return Vec::new();
    };
    if !file.language(db).is_kotlin() {
        return Vec::new();
    }
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let base = crate::body_base_offset(db, func);
    let Some(node) = site.node_in_file(&root, base) else {
        return Vec::new();
    };
    let body = crate::function_body(db, func);
    node.ancestors()
        .skip(1)
        .take_while(|ancestor| ancestor.text_range().start() >= base)
        .filter_map(|ancestor| {
            let binding = body.source_map.binding_for_node(&ancestor, base)?;
            let owner = local_function_type_param_owner(db, func, binding)?;
            let (_, _, params) = local_function_type_params(db, owner)?;
            Some((owner, params))
        })
        .collect()
}

/// The type parameters the class `tid` declares (JLS 8.1.2), the list every
/// reader of a class's own type parameters asks for. A local class's are on
/// its record in the declaring body, which `vlie_declaration_index::type_decl` can't read;
/// an anonymous class declares none (JLS 15.9.5); any other class's come
/// from its declaration, a library class's from the copy `view` reads
/// (ADR-0620). The owner of a local or anonymous class method's type
/// parameters lists that method's (ADR-0651).
pub fn class_type_params<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Arc<[vlie_declaration_types::TypeParamDecl]> {
    match tid.origin_ref(db) {
        DeclOrigin::InnerMethodTypeParams { class_origin, .. } => {
            let source = match class_origin.as_ref() {
                DeclOrigin::Local { file, .. }
                | DeclOrigin::Anonymous { file, .. }
                | DeclOrigin::Source(file) => Some(*file),
                _ => None,
            };
            inner_method_type_params(db, tid)
                .map(|tps| type_param_decls(db, source, &tps))
                .unwrap_or_else(|| Arc::from([]))
        }
        DeclOrigin::LocalFunctionTypeParams { file, .. } => local_function_type_params(db, tid)
            .map(|(_, _, params)| type_param_decls(db, Some(*file), &params))
            .unwrap_or_else(|| Arc::from([])),
        DeclOrigin::Local { file, .. } => {
            let source = Some(*file);
            declaring_body(db, tid)
                .and_then(|(func, index)| {
                    let body = &crate::function_body(db, func).body;
                    let info = body.local_classes.get(index as usize)?;
                    Some(type_param_decls(db, source, &info.type_params))
                })
                .unwrap_or_else(|| Arc::from([]))
        }
        _ => vlie_declaration_index::type_decl_in(db, view, tid).type_params(db),
    }
}

fn type_param_decls(
    db: &dyn Db,
    source: Option<FileId>,
    type_params: &[vlie_item_tree::TypeParam],
) -> Arc<[vlie_declaration_types::TypeParamDecl]> {
    type_params
        .iter()
        .map(|tp| vlie_declaration_types::TypeParamDecl {
            name: tp.name.clone(),
            bounds: tp.bounds.clone(),
            variance: tp.variance,
            is_reified: tp.is_reified,
            is_only_input_types: vlie_declaration_index::has_only_input_types(
                db,
                source,
                &tp.annotations,
            ),
        })
        .collect()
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
    match tid.origin_ref(db) {
        DeclOrigin::Anonymous { .. } => true,
        DeclOrigin::Local { .. } => {
            let Some((func, index)) = declaring_body(db, tid) else {
                return false;
            };
            let bwsm = crate::function_body(db, func);
            let Some(info) = bwsm.body.local_classes.get(index as usize) else {
                return false;
            };
            if info.kind != vlie_item_tree::ClassKind::Class {
                return false;
            }
            if info
                .parent_local_index
                .and_then(|p| bwsm.body.local_classes.get(p as usize))
                .is_some_and(|p| {
                    matches!(
                        p.kind,
                        vlie_item_tree::ClassKind::Interface
                            | vlie_item_tree::ClassKind::AnnotationDecl
                    )
                })
            {
                return false;
            }
            let Some(item) = local_class_item(db, tid) else {
                return false;
            };
            !item.modifiers.contains(vlie_item_tree::Modifiers::STATIC)
        }
        _ => false,
    }
}
