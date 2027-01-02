// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lexical scope-tower, implicit-receiver, local/anonymous class, and
//! enclosing-class lookup steps.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use smallvec::{SmallVec, smallvec};
use smol_str::SmolStr;
use vlie_hir_queries::{BindingId, BodyWithSourceMap, FunctionLoc, ImplicitReceiverKind, ScopeIdx};
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};

use crate::import_map::FileImportMap;
use crate::receivers;
use crate::types::{Namespace, ResolvedName};

use super::member_closure::{
    members_over_type_closure_impl, members_over_type_closure_instance, supertypes_of,
};
use super::member_shape::is_interface_type;
use super::visibility::type_is_visible;
use super::{ResolutionFacts, UseSite, kotlin_scopes, lookup, shared};
pub use vlie_declaration_resolution::enclosing_type_ids;

type Names<'db> = SmallVec<[ResolvedName<'db>; 1]>;

/// Step 1: the binding named `name` of the nearest scope that is `scope` or
/// encloses it, is in force under `facts`, and satisfies `takes`.
///
/// Reads the body's name-indexed scope table (`BodyScopes::variables_named`),
/// so lookups remain O(1)/O(log k) at any scope depth (REQ-7424). A Java
/// `Pattern` scope carrying `introduced_by` is judged lazily with
/// `introduction_in_force`. Passing `takes` into the walk ensures that a
/// conditional binding rejected by a caller predicate falls through to outer
/// bindings of the same name.
pub(super) fn walk_scope_tower_locals<'db>(
    db: &'db dyn Db,
    site: &super::UseSite<'_, 'db>,
    name: &str,
    facts: &dyn ResolutionFacts<'db>,
    takes: &dyn Fn(&ResolvedName<'db>) -> bool,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let is_enhanced = |switch| facts.switch_is_enhanced(db, site.func, switch);
    crate::completion::local_named_in_force_matching(
        db,
        site.imports,
        site.func,
        site.body,
        site.scope,
        name,
        &is_enhanced,
        &|binding| takes(&ResolvedName::Local(binding)),
    )
    .map(|binding| smallvec![ResolvedName::Local(binding)])
    .unwrap_or_default()
}

/// Step 2: the members named `name` of the first extension receiver in force
/// at `scope` that has any.
///
/// The receivers come from `receivers::compute_static_receivers` in the order
/// of `receivers::receivers_in_force`. The dispatch receiver is the innermost
/// enclosing class, so its members are the next step's: the same class read
/// here would hide the overloads it inherits. An extension receiver is a
/// value, which has no static member or enum entry of its class, and its
/// private members are in scope only inside that class.
pub(super) fn walk_extension_receivers<'db>(
    db: &'db dyn Db,
    site: &UseSite<'_, 'db>,
    name: &str,
    enforce_visibility: bool,
    select: &dyn Fn(Names<'db>) -> Names<'db>,
) -> Names<'db> {
    let from_file = site.func.file(db);
    let static_receivers = receivers::compute_static_receivers(db, site.imports, site.func);
    let enclosing = enclosing_type_ids(db, site.func);
    let accessible = |member: &ResolvedName<'db>| {
        !enforce_visibility
            || !is_private(db, from_file, member)
            || matches!(member, ResolvedName::Member { owner, .. } if enclosing.contains(owner))
    };
    for receiver in
        receivers::receivers_in_force(db, from_file, site.body, site.scope, &static_receivers)
            .filter(|receiver| receiver.kind == ImplicitReceiverKind::Extension)
    {
        let found = members_over_type_closure_instance(
            db,
            receiver.type_id,
            name,
            from_file,
            enforce_visibility,
        )
        .into_iter()
        .filter(|member| !is_static_member(db, from_file, member) && accessible(member))
        .filter_map(|member| match member {
            ResolvedName::Member {
                owner,
                member_index,
            } => Some(ResolvedName::Extension {
                receiver: owner,
                member_index,
            }),
            _ => None,
        })
        .collect();
        let found = select(found);
        if !found.is_empty() {
            return found;
        }
    }
    SmallVec::new()
}

/// The scopes between a method of an anonymous or local class and the classes
/// around it, innermost first (JLS 6.5.6.1, 8.1.3, 15.9.5): the class's own
/// members, inherited members, declared/inherited nested types, and (for Java)
/// the locals of the declaring body in scope at the class's declaration.
///
/// Walks nested body-local/anonymous classes iteratively with a cycle guard so
/// deeply nested declarations never overflow the stack (REQ-9889).
pub(super) fn anonymous_class_scope<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    name: &str,
    mode: lookup::Mode,
    facts: &dyn ResolutionFacts<'db>,
    keep: &dyn Fn(Names<'db>) -> Names<'db>,
) -> Names<'db> {
    use vlie_hir_queries::InnerClass;
    let enforce_visibility = mode.check_access();
    let ns = mode.namespace();
    let include_types = ns != Namespace::Value;
    let want_values = ns != Namespace::Type;
    let is_kotlin = file_import_map.language.is_kotlin();
    let file = func.file(db);
    let package = shared::package_to_string(&file_import_map.package);
    let asked = MembersAsked {
        from_file: file,
        from_package: &package,
        name,
        ns,
        enforce_visibility,
        calls: mode == lookup::Mode::KotlinCallee(Namespace::Both),
        keep,
    };

    let mut current = func;
    let mut visited = FxHashSet::default();
    while let Some(class) = current.inner_class(db) {
        if !visited.insert(current) {
            break;
        }
        let creator = vlie_hir_queries::declaring_function(db, current);
        let creator_body = vlie_hir_queries::function_body(db, creator);

        let mut outermost = class;
        for layer in class_layers(&creator_body.body, class) {
            let owner = match layer {
                InnerClass::Anonymous(anon_idx) => Some(vlie_hir_queries::anonymous_class_type_id(
                    db, creator, anon_idx,
                )),
                InnerClass::Local(local_index) => vlie_hir_queries::local_class_type_id(
                    db,
                    &creator_body.body,
                    creator,
                    local_index,
                ),
            };
            if let Some(owner) = owner {
                if is_kotlin {
                    // An object of a class in a body holds what is around it.
                    let found = kotlin_class_members(db, owner, &[owner], true, &asked);
                    if !found.is_empty() {
                        return found;
                    }
                    outermost = layer;
                    continue;
                }
                let mut found = if want_values {
                    members_over_type_closure_impl(db, owner, name, file, enforce_visibility)
                } else {
                    SmallVec::new()
                };
                if include_types {
                    let nested = crate::resolved_nested_types(
                        db,
                        owner,
                        vlie_salsa::Name::new(db, SmolStr::new(name)),
                    );
                    for &nested_tid in nested.iter() {
                        if !enforce_visibility
                            || matches!(nested_tid.origin(db), DeclOrigin::Local { .. })
                            || type_is_visible(db, nested_tid, file, package.as_str())
                        {
                            found.push(ResolvedName::Type(nested_tid));
                        }
                    }
                }
                let found = keep(found);
                if !found.is_empty() {
                    return found;
                }
            }
            outermost = layer;
        }

        // In Kotlin, `Lookup::captured` already searched every enclosing
        // body's locals ahead of class layers. Only Java captures locals
        // interleaved between class layers.
        if !is_kotlin && want_values {
            let scope = capture_scope(&creator_body, outermost);
            let is_enhanced = |switch| facts.switch_is_enhanced(db, creator, switch);
            let captured = crate::completion::local_named_in_force_matching(
                db,
                file_import_map,
                creator,
                &creator_body,
                scope,
                name,
                &is_enhanced,
                &|binding| {
                    !keep(smallvec![ResolvedName::Captured {
                        owner: creator,
                        binding,
                    }])
                    .is_empty()
                },
            )
            .map(|binding| {
                keep(smallvec![ResolvedName::Captured {
                    owner: creator,
                    binding,
                }])
            })
            .unwrap_or_default();
            if !captured.is_empty() {
                return captured;
            }
        }
        current = creator;
    }
    SmallVec::new()
}

/// The scope of `creator_body` whose locals a class declared in it captures:
/// the scope `outermost` (the outermost local or anonymous class around the
/// body reading them) is declared in, or the body's root when lowering
/// recorded none.
pub fn capture_scope<'db>(
    creator_body: &BodyWithSourceMap<'db>,
    outermost: vlie_hir_queries::InnerClass,
) -> ScopeIdx<'db> {
    use vlie_hir_queries::InnerClass;
    let scope = match outermost {
        InnerClass::Anonymous(index) => creator_body
            .body
            .anonymous_classes
            .get(index as usize)
            .and_then(|info| info.declaration_site.as_ref())
            .and_then(|ptr| creator_body.source_map.expr_for_source(ptr))
            .and_then(|e| creator_body.scopes.expr_scopes.get(e).copied()),
        InnerClass::Local(index) => creator_body
            .scopes
            .local_class_scopes
            .get(index as usize)
            .copied(),
    };
    scope.unwrap_or(creator_body.scopes.root)
}

/// Where a class declared in a body captures that body's locals.
pub struct CaptureSite<'db> {
    /// The body that declares the class.
    pub owner: FunctionLoc<'db>,
    /// That body, lowered.
    pub body: Arc<BodyWithSourceMap<'db>>,
    /// The outermost class around the member within that body.
    pub class: vlie_hir_queries::InnerClass,
    /// The scope at that class's declaration.
    pub scope: ScopeIdx<'db>,
}

/// Where the local or anonymous class `func` is a member of captures the
/// locals of the body declaring it (JLS 6.3, 15.9.5). `None` for a member of
/// a class the item tree declares.
pub fn capture_site<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Option<CaptureSite<'db>> {
    let class = func.inner_class(db)?;
    let owner = vlie_hir_queries::declaring_function(db, func);
    let body = vlie_hir_queries::function_body(db, owner);
    let class = *class_layers(&body.body, class).last()?;
    let scope = capture_scope(&body, class);
    Some(CaptureSite {
        owner,
        body,
        class,
        scope,
    })
}

/// A local of a body around the class a member body belongs to, which a
/// simple name in that member body names (JLS 6.3, 15.9.5).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct CapturedLocal<'db> {
    /// The body that declares the local.
    pub owner: FunctionLoc<'db>,
    /// The local, a binding of `owner`'s body.
    pub binding: BindingId<'db>,
}

/// The nearest local variable `name` of the bodies around the class `func` is a
/// member of, in scope where that class is declared, innermost body first.
/// `None` when `func` is no member of a class declared in a body, or no
/// body around it declares such a value. A local value of `func`'s own body
/// hides every one this returns; the caller checks that first.
pub fn captured_local<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    name: &str,
) -> Option<CapturedLocal<'db>> {
    let mut inner = func;
    let mut visited = FxHashSet::default();
    while visited.insert(inner)
        && let Some(site) = capture_site(db, inner)
    {
        let named = site.body.scopes.variables_named(site.scope, name).next();
        if let Some((_, binding)) = named {
            return Some(CapturedLocal {
                owner: site.owner,
                binding,
            });
        }
        inner = site.owner;
    }
    None
}

/// `class` and each class enclosing it within the method body, innermost
/// first: a local member type's owners up to the outermost one, then the
/// anonymous class whose body that one is declared in, if any.
pub fn class_layers(
    body: &vlie_hir_queries::Body<'_>,
    class: vlie_hir_queries::InnerClass,
) -> Vec<vlie_hir_queries::InnerClass> {
    use vlie_hir_queries::InnerClass;
    let mut layers = vec![class];
    let InnerClass::Local(mut index) = class else {
        return layers;
    };
    let mut seen = FxHashSet::default();
    seen.insert(index);
    while let Some(info) = body.local_classes.get(index as usize) {
        match (info.parent_local_index, info.parent_anonymous_index) {
            (Some(parent), _) => {
                if !seen.insert(parent) {
                    break;
                }
                layers.push(InnerClass::Local(parent));
                index = parent;
            }
            (None, Some(anon)) => {
                layers.push(InnerClass::Anonymous(anon));
                break;
            }
            (None, None) => break,
        }
    }
    layers
}

/// What a name asks of the classes around its use.
pub(super) struct MembersAsked<'a, 'db> {
    /// The file the name is written in.
    pub(super) from_file: FileId,
    /// The package of that file.
    pub(super) from_package: &'a str,
    pub(super) name: &'a str,
    pub(super) ns: Namespace,
    pub(super) enforce_visibility: bool,
    /// Whether the name is called, so a typealias stands for a constructor
    /// that the file's Kotlin API version has to have.
    pub(super) calls: bool,
    /// What the use takes of one level's candidates.
    pub(super) keep: &'a dyn Fn(Names<'db>) -> Names<'db>,
}

/// What the classes around a use have under a name.
pub(super) struct EnclosingMembers<'db> {
    /// What the use reaches, of the nearest class that has any.
    pub(super) reached: Names<'db>,
    /// The instance members of the nearest Kotlin class whose instance the use
    /// doesn't hold. Every scope further out comes before them, so they answer
    /// only a name nothing else has, for the report of the access.
    pub(super) unheld: Names<'db>,
}

/// Step 3: the members and nested types a name means in the first of
/// `enclosing`, innermost first, that has one the use takes.
///
/// A simple name means a member or nested type of the innermost enclosing
/// class that has one, own or inherited, and only when none has one the next
/// class out (JLS 6.5.5.1, 6.5.6.1, 15.12.1). A Kotlin class that isn't
/// `inner` holds no instance of the class around it, so the instance members
/// of every class further out but an object's are passed over.
pub(super) fn members_of_enclosing<'db>(
    db: &'db dyn Db,
    enclosing: &[TypeId<'db>],
    asked: &MembersAsked<'_, 'db>,
) -> EnclosingMembers<'db> {
    let from_file = asked.from_file;
    let is_kotlin = db
        .lookup_file(from_file)
        .is_some_and(|sf| sf.language(db).is_kotlin());
    let mut unheld = Names::new();
    for (owner, held) in with_held_instances(db, from_file, enclosing) {
        let found = if is_kotlin {
            if !held && unheld.is_empty() && asked.ns != Namespace::Type {
                unheld = (asked.keep)(instance_members(db, owner, asked));
            }
            kotlin_class_members(db, owner, enclosing, held, asked)
        } else {
            let mut members = if asked.ns != Namespace::Type {
                members_over_type_closure_impl(
                    db,
                    owner,
                    asked.name,
                    from_file,
                    asked.enforce_visibility,
                )
            } else {
                Names::new()
            };
            if asked.ns != Namespace::Value {
                extend_nested_types(db, owner, asked, &mut members);
            }
            (asked.keep)(members)
        };
        if !found.is_empty() {
            return EnclosingMembers {
                reached: found,
                unheld: Names::new(),
            };
        }
    }
    EnclosingMembers {
        reached: Names::new(),
        unheld,
    }
}

/// Each of the `enclosing` classes of a Kotlin declaration, innermost first,
/// with whether the declaration holds an instance of it. A class that isn't
/// `inner` holds none of the classes around it, and every object is its own
/// instance.
pub fn with_held_instances<'db>(
    db: &'db dyn Db,
    from_file: FileId,
    enclosing: &[TypeId<'db>],
) -> impl Iterator<Item = (TypeId<'db>, bool)> {
    enclosing.iter().scan(true, move |held, &class| {
        let decl = vlie_declaration_index::type_decl_from(db, from_file, class);
        let is_object = matches!(
            decl.kind(db),
            vlie_declaration_types::DeclKind::Object
                | vlie_declaration_types::DeclKind::CompanionObject
        );
        let holds = *held || is_object;
        *held &= decl.is_inner_class(db);
        Some((class, holds))
    })
}

/// `class` and its superclasses, nearest first: the classes whose static
/// scopes and companions a Kotlin class body has (kotlinc's
/// `collectTowerDataElementsForClass`). An interface gives it neither.
pub fn superclass_chain<'db>(
    db: &'db dyn Db,
    from_file: FileId,
    class: TypeId<'db>,
) -> impl Iterator<Item = TypeId<'db>> {
    let mut seen = FxHashSet::default();
    std::iter::successors(Some(class), move |&class| {
        supertypes_of(db, from_file, class)
            .into_iter()
            .rfind(|&supertype| !is_interface_type(db, supertype))
    })
    .take_while(move |&class| seen.insert(class))
}

/// What a name means in the scopes of one Kotlin class around its use, in the
/// order of kotlinc's scope tower: the members of its instance when `held`,
/// then for the class and each superclass its static scope and the members of
/// its companion. No scope of an interface the class implements is among them,
/// and nothing that is private in a superclass.
fn kotlin_class_members<'db>(
    db: &'db dyn Db,
    class: TypeId<'db>,
    access: &[TypeId<'db>],
    held: bool,
    asked: &MembersAsked<'_, 'db>,
) -> Names<'db> {
    let want_values = asked.ns != Namespace::Type;
    if held && want_values {
        let found = (asked.keep)(instance_members(db, class, asked));
        if !found.is_empty() {
            return found;
        }
    }
    let view = vlie_declaration_index::ClassViewKey::of_file(db, asked.from_file);
    for level in superclass_chain(db, asked.from_file, class) {
        let hides = |name: &ResolvedName<'db>| {
            level != class && asked.enforce_visibility && is_private(db, asked.from_file, name)
        };
        let mut found = static_scope(db, view, level, access, asked);
        found.retain(|name| !hides(name));
        let found = (asked.keep)(found);
        if !found.is_empty() {
            return found;
        }
        if want_values
            && let Some(companion) = vlie_declaration_index::companion_type_id_in(db, view, level)
            && !hides(&ResolvedName::Type(companion))
        {
            let mut found = members_over_type_closure_impl(
                db,
                companion,
                asked.name,
                asked.from_file,
                asked.enforce_visibility,
            );
            found.retain(|name| !hides(name));
            let found = (asked.keep)(found);
            if !found.is_empty() {
                return found;
            }
        }
    }
    Names::new()
}

/// The own and inherited members of `class` that an instance of it has.
fn instance_members<'db>(
    db: &'db dyn Db,
    class: TypeId<'db>,
    asked: &MembersAsked<'_, 'db>,
) -> Names<'db> {
    let mut members = members_over_type_closure_instance(
        db,
        class,
        asked.name,
        asked.from_file,
        asked.enforce_visibility,
    );
    members.retain(|member| !is_static_member(db, asked.from_file, member));
    members
}

/// What `class` has under a name without an instance: its enum entries, its
/// nested classes and typealiases, and for a class written in Java the static
/// members it declares and inherits. A Kotlin class has no static member of
/// its superclass, which has its own static scope.
fn static_scope<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    class: TypeId<'db>,
    access: &[TypeId<'db>],
    asked: &MembersAsked<'_, 'db>,
) -> Names<'db> {
    let mut names = Names::new();
    let from_file = asked.from_file;
    if asked.ns != Namespace::Type {
        let inherits_statics = !is_kotlin_declared(db, from_file, class);
        names.extend(
            members_over_type_closure_impl(
                db,
                class,
                asked.name,
                from_file,
                asked.enforce_visibility,
            )
            .into_iter()
            .filter(|member| {
                is_static_member(db, from_file, member)
                    && (inherits_statics
                        || matches!(member, ResolvedName::Member { owner, .. } if *owner == class))
            }),
        );
    }
    if asked.ns == Namespace::Value {
        return names;
    }
    if matches!(
        class.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        let name = vlie_salsa::Name::new(db, SmolStr::new(asked.name));
        names.extend(
            crate::resolved_nested_types(db, class, name)
                .iter()
                .filter(|nested| matches!(nested.origin(db), DeclOrigin::Local { .. }))
                .map(|&nested| ResolvedName::Type(nested)),
        );
        return names;
    }
    names.extend(
        vlie_declaration_index::declared_nested_type_id_in(db, view, class, asked.name)
            .filter(|&nested| {
                !asked.enforce_visibility
                    || type_is_visible(db, nested, from_file, asked.from_package)
            })
            .map(ResolvedName::Type),
    );
    names.extend(
        enclosing_alias_class(
            db,
            from_file,
            class,
            access,
            asked.name,
            asked.calls,
            asked.enforce_visibility,
        )
        .map(ResolvedName::Type),
    );
    names
}

/// The class selected by a nested Kotlin typealias in this classifier
/// scope, with API availability required when the use asks for it.
pub fn enclosing_alias_class<'db>(
    db: &'db dyn Db,
    from_file: FileId,
    class: TypeId<'db>,
    access: &[TypeId<'db>],
    name: &str,
    available_only: bool,
    enforce_visibility: bool,
) -> Option<TypeId<'db>> {
    let enclosing = [class];
    let scope = vlie_declaration_index::TypeScope::in_classes(db, from_file, &enclosing);
    vlie_declarations_kotlin::enclosing_type_alias_at(
        db,
        scope,
        access,
        &vlie_item_tree::Name::new(name),
        available_only,
        enforce_visibility,
    )
    .and_then(|alias| kotlin_scopes::aliased_class(db, from_file, alias))
}

/// Names of the nested aliases a class declares. Resolution of the names
/// uses [`enclosing_alias_class`], including availability.
pub fn nested_alias_names<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    class: TypeId<'db>,
) -> Vec<SmolStr> {
    let mut names = vlie_declarations_kotlin::declared_type_alias_names(db, view, class);
    if let Some(companion) =
        vlie_declarations_kotlin::companion_classifier_scope(db, view, class, None)
    {
        names.extend(vlie_declarations_kotlin::declared_type_alias_names(
            db, view, companion,
        ));
    }
    names
}

/// Whether `member` belongs to its class and not to an instance: an enum entry
/// or what every enum class has beside them, as `values()`, or a static member
/// of a class written in Java. What Kotlin compiles to a static member, such as
/// a `const` property, stays a member of its object.
pub fn is_static_member<'db>(
    db: &'db dyn Db,
    from_file: FileId,
    member: &ResolvedName<'db>,
) -> bool {
    use vlie_declaration_types::MemberDeclKind;
    use vlie_item_tree::{MemberItem, Modifiers};
    let ResolvedName::Member {
        owner,
        member_index,
    } = *member
    else {
        return false;
    };
    if let Some(members) = vlie_hir_queries::local_or_anon_members(db, owner) {
        return matches!(
            members.get(member_index as usize),
            Some(MemberItem::EnumConstant(_))
        );
    }
    let class = vlie_declaration_index::type_decl_from(db, from_file, owner);
    class.member(db, member_index).is_some_and(|m| {
        matches!(m.kind, MemberDeclKind::EnumConstant)
            || (m.modifiers.contains(Modifiers::STATIC)
                && (class.kind(db) == vlie_declaration_types::DeclKind::Enum
                    || !is_kotlin_declared(db, from_file, owner)))
    })
}

/// Whether the class or member `name` is declared private. A member of a class
/// in a body is in reach of that body alone, whatever it says.
fn is_private<'db>(db: &'db dyn Db, from_file: FileId, name: &ResolvedName<'db>) -> bool {
    let visibility = match *name {
        ResolvedName::Type(class) => {
            Some(vlie_declaration_index::type_decl_from(db, from_file, class).visibility(db))
        }
        ResolvedName::Member {
            owner,
            member_index,
        } => vlie_declaration_index::type_decl_from(db, from_file, owner)
            .member(db, member_index)
            .map(|member| member.visibility),
        _ => None,
    };
    visibility == Some(vlie_item_tree::Visibility::Private)
}

/// Whether `class` is written in Kotlin, whichever form it is read from.
pub fn is_kotlin_declared<'db>(db: &'db dyn Db, from_file: FileId, class: TypeId<'db>) -> bool {
    match class.origin(db) {
        DeclOrigin::Source(file)
        | DeclOrigin::Local { file, .. }
        | DeclOrigin::Anonymous { file, .. } => db
            .lookup_file(file)
            .is_some_and(|sf| sf.language(db).is_kotlin()),
        _ => vlie_declaration_index::type_decl_from(db, from_file, class)
            .kotlin_class_info()
            .is_some(),
    }
}

/// Append declared or inherited nested types of `owner` with the name asked
/// for, filtered by visibility when the use enforces it.
fn extend_nested_types<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    asked: &MembersAsked<'_, 'db>,
    out: &mut Names<'db>,
) {
    let view = vlie_declaration_index::ClassViewKey::of_file(db, asked.from_file);
    let nested: SmallVec<[TypeId<'db>; 1]> = if let Some(own) =
        vlie_declaration_index::declared_nested_type_id_in(db, view, owner, asked.name)
    {
        smallvec![own]
    } else {
        crate::inherited_nested_types_in(db, view, owner, asked.name)
            .into_iter()
            .map(|(class, _)| class)
            .collect()
    };
    out.extend(
        nested
            .into_iter()
            .filter(|&class| {
                !asked.enforce_visibility
                    || type_is_visible(db, class, asked.from_file, asked.from_package)
            })
            .map(ResolvedName::Type),
    );
}
