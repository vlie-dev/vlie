// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin implicit receiver resolution — Step 2 of `resolve_name_in_body`.
//!
//! Computes the implicit receivers (`this`) visible at a given scope in a Kotlin
//! function body and checks the DSL marker restriction that hides outer receivers
//! when they share a DSL marker with an inner receiver.
//!
//! ## What is statically resolvable
//!
//! Two categories of receivers can be computed without type inference:
//!
//! - **Class dispatch receiver** — when a non-static method runs inside a class,
//!   `this: OwningClass` is a dispatch receiver. The class `TypeId` is derivable
//!   from `FunctionLoc` alone (same structural derivation as `enclosing_type_id`
//!   in `resolve.rs`).
//!
//! - **Extension function receiver** — `fun Foo.bar() { … }` has `this: Foo`
//!   as an extension receiver. The receiver `TypeRef` lives in `FunctionItem`.
//!   Simple named types can be resolved via `file_import_map` and
//!   `workspace_type_index`.
//!
//!   A receiver type that is a type parameter stands for its bounds.
//!
//! The receiver of a function literal (`with(obj) { … }`) is the type
//! inference gives it, so `vlie-infer` searches those receivers itself.
//!
//! ## DSL marker restriction
//!
//! An annotation class annotated with `@kotlin.DslMarker` is a DSL marker. A
//! receiver whose type carries one, itself or through a supertype, hides
//! every receiver further out that carries the same one. Those are reached
//! only through an explicit `this@label` (REQ-2526).

use std::sync::Arc;

use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_def::{MemberItem, Modifiers, Name, TypeRef};
use vlie_hir::{BodyWithSourceMap, FunctionLoc, ImplicitReceiver, ImplicitReceiverKind, ScopeIdx};
use vlie_salsa::{Db, DeclOrigin, TypeId};

use crate::import_map::FileImportMap;
use crate::types::ImportTarget;
use crate::types::StarImport;
use crate::types::StarImportSource;

/// Static receivers in lexical order. The extension function introduces a
/// receiver inside the dispatch receiver's class scope (REQ-2524).
///
/// They are the function scope's. The receiver of a function literal inside
/// it is the type inference gives it, which `vlie-infer` searches first.
pub fn compute_static_receivers<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
) -> SmallVec<[ImplicitReceiver<'db>; 2]> {
    let mut receivers: SmallVec<[ImplicitReceiver<'db>; 2]> = SmallVec::new();

    receivers.extend(compute_extension_receivers(db, file_import_map, func));
    if let Some(dispatch) = compute_dispatch_receiver(db, func) {
        receivers.push(dispatch);
    }

    receivers
}

/// The receivers of `static_receivers`, the ones [`compute_static_receivers`]
/// gives for the body, in force at `scope` of `bws`, in the order a simple
/// name searches them.
///
/// An outer receiver that shares a DSL marker with an inner receiver in
/// force is hidden and left out (it is reachable only as `this@label`).
/// Whether one is hidden depends on the receivers before it alone, never on
/// the name sought, so the walk is the same for every name. Each receiver's
/// markers are read only when the walk reaches it, so a caller that stops
/// at the first receiver declaring its name reads no others.
pub(crate) fn receivers_in_force<'a, 'db>(
    db: &'db dyn Db,
    from: vlie_salsa::FileId,
    bws: &'a BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    static_receivers: &'a [ImplicitReceiver<'db>],
) -> impl Iterator<Item = &'a ImplicitReceiver<'db>> + 'a {
    let in_body = bws.scopes.encloses(bws.scopes.root, scope);
    let file = db.lookup_file(from);
    let mut seen_markers: SmallVec<[TypeId<'db>; 4]> = SmallVec::new();
    in_body
        .then_some(static_receivers)
        .into_iter()
        .flatten()
        .filter(move |receiver| {
            let Some(file) = file else {
                return true;
            };
            let markers = dsl_markers_of(db, file, receiver.type_id);
            if !seen_markers.is_empty() && markers.iter().any(|m| seen_markers.contains(m)) {
                return false;
            }
            seen_markers.extend(markers.iter().copied());
            true
        })
}

/// Class dispatch receiver for the root Function scope, if applicable.
///
/// Returns `None` for:
/// - top-level functions (no enclosing class)
/// - static methods (`Modifiers::STATIC`)
///
/// A member class's method dispatches on the member class itself.
fn compute_dispatch_receiver<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Option<ImplicitReceiver<'db>> {
    let loc = func.item_loc(db)?;
    let file = func.file(db);
    let source_file = db.lookup_file(file)?;
    let tree = vlie_def::queries::item_tree(db, source_file);

    vlie_def::navigate_class_item(tree, loc)?;

    // Static methods have no implicit dispatch receiver; a default
    // constructor and an annotation body are no member, so the class's own
    // receiver stands.
    if let Some(index) = func.member(db)
        && let Some(member) = vlie_def::class_member(tree, loc, index)
        && member_modifiers(member).contains(Modifiers::STATIC)
    {
        return None;
    }

    let fqn = vlie_def::compute_fqn(file, tree, loc);
    if fqn.class_path.is_empty() {
        return None;
    }
    let type_id = TypeId::new(db, DeclOrigin::Source(file), fqn);

    Some(ImplicitReceiver {
        type_id,
        label: None,
        kind: ImplicitReceiverKind::Dispatch,
    })
}

/// The receivers of an extension function's or property's body. One whose
/// receiver type names a class has that class, and one whose receiver type
/// is a type parameter has the class of each of the parameter's bounds, in
/// their order. Empty when the declaration is no extension or its receiver
/// type names no class, as a function type.
fn compute_extension_receivers<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
) -> SmallVec<[ImplicitReceiver<'db>; 1]> {
    let Some((receiver, type_params)) = extension_receiver_of(db, func) else {
        return SmallVec::new();
    };
    let mut types = SmallVec::<[TypeId<'db>; 1]>::new();
    add_receiver_classes(
        db,
        file_import_map,
        &receiver,
        &type_params,
        &mut Vec::new(),
        &mut types,
    );
    types
        .into_iter()
        .map(|type_id| ImplicitReceiver {
            type_id,
            label: None,
            kind: ImplicitReceiverKind::Extension,
        })
        .collect()
}

/// Add the classes `receiver` has the members of to `out`: its own, or those
/// of its bounds when it names one of `type_params`, which may name another.
fn add_receiver_classes<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    receiver: &TypeRef,
    type_params: &[vlie_def::TypeParam],
    visited: &mut Vec<Name>,
    out: &mut SmallVec<[TypeId<'db>; 1]>,
) {
    let mut receiver = receiver;
    while let TypeRef::Annotated { inner, .. } | TypeRef::DefinitelyNonNull(inner) = receiver {
        receiver = inner;
    }
    if let TypeRef::Named {
        qualifier, name, ..
    } = receiver
        && qualifier.is_empty()
        && let Some(param) = type_params.iter().find(|p| p.name == *name)
    {
        if visited.contains(name) {
            return;
        }
        visited.push(name.clone());
        for bound in param.bounds.iter() {
            add_receiver_classes(db, file_import_map, bound, type_params, visited, out);
        }
        return;
    }
    if let Some(class) = resolve_type_ref_to_id(db, file_import_map, receiver)
        && !out.contains(&class)
    {
        out.push(class);
    }
}

/// The receiver type an extension function or property declares, with the
/// type parameters in scope of it: its own and those of the classes around
/// it, innermost first.
fn extension_receiver_of<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Option<(TypeRef, Vec<vlie_def::TypeParam>)> {
    let loc = func.item_loc(db)?;
    let source_file = db.lookup_file(func.file(db))?;
    let tree = vlie_def::queries::item_tree(db, source_file);

    let (receiver, own) = if let Some(property) = func.property_item(db, tree) {
        (&property.receiver_type, &property.type_params)
    } else {
        let function = func.function_item(db, tree)?;
        (&function.receiver_type, &function.type_params)
    };
    let mut type_params = own.to_vec();
    for depth in (0..=loc.nesting.len()).rev() {
        let outer = vlie_def::ItemLoc {
            top_level: loc.top_level,
            nesting: loc.nesting[..depth].into(),
        };
        if let Some(class) = vlie_def::navigate_class_item(tree, &outer) {
            type_params.extend(class.type_params.iter().cloned());
        }
    }
    Some((receiver.clone()?, type_params))
}

/// Resolve a `TypeRef` written *inside* a class, honouring JLS 6.4.1 and
/// 6.5.5.1: a simple type name is first looked up in the scope of each
/// enclosing class, innermost class first, among the member types it
/// declares, its type parameters and the member types it inherits, in that
/// order, and only then in the compilation unit's imports, its package and
/// its on-demand imports ([`resolve_type_ref_to_id`]). A type variable names
/// no class, so a name that denotes one resolves to `None`.
///
/// `enclosing_class_path` is the declaring class's own nesting
/// (`["ExistingPropertyTest", "Dog"]` for a member of that nested class).
/// Without the member tier, `class Dog extends Animal` inside
/// `ExistingPropertyTest` resolved `Animal` by simple name alone and could
/// land on an unrelated same-named nested class from another compilation
/// unit — jackson-databind's test tree declares 24 nested `Animal` classes,
/// 11 of them in one package — and a member type inherited from a supertype
/// was never found by its simple name. An already-qualified reference is
/// passed straight through.
pub fn resolve_type_ref_to_id_in_class_scope<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &TypeRef,
    enclosing_class_path: &[smol_str::SmolStr],
) -> Option<TypeId<'db>> {
    resolve_in_class_scope(
        db,
        file_import_map,
        type_ref,
        enclosing_class_path,
        &mut Vec::new(),
    )
}

/// A type variable whose bounds a resolution is reading: its class, `None`
/// for a type parameter of the method or constructor the resolution starts
/// in, and its name.
type VisitingTypeVar<'db> = (Option<TypeId<'db>>, Name);

/// [`resolve_type_ref_to_id_in_class_scope`], with the type variables whose
/// bounds the resolution is already reading in `visiting`, so a bound that
/// leads back to one of them, `class C<T extends U.X, U extends T.Y>`, ends
/// instead of recursing forever.
fn resolve_in_class_scope<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &TypeRef,
    enclosing_class_path: &[smol_str::SmolStr],
    visiting: &mut Vec<VisitingTypeVar<'db>>,
) -> Option<TypeId<'db>> {
    let type_ref = type_ref.unannotated();
    if file_import_map.language.is_kotlin() && !enclosing_class_path.is_empty() {
        let class = class_on_path(db, file_import_map, enclosing_class_path);
        let enclosing = vlie_def::class_and_enclosing(db, class);
        if let Some(aliased) =
            vlie_def::expand_enclosing_type_alias(db, file_import_map.file, &enclosing, type_ref)
        {
            return resolve_type_ref_to_id(db, file_import_map, &aliased);
        }
    }
    if let TypeRef::Named {
        qualifier, name, ..
    } = type_ref
    {
        match qualifier.split_first() {
            // A type variable of the name names no class, and shadows every
            // type of its name the file imports.
            None => match innermost_class_scope_name(
                db,
                file_import_map,
                enclosing_class_path,
                name.as_str(),
            ) {
                Some(ClassScopeName {
                    denotes: ClassScopeDenotes::Members(members),
                    ..
                }) => {
                    if let [only] = members.as_slice() {
                        return Some(*only);
                    }
                }
                Some(ClassScopeName {
                    denotes: ClassScopeDenotes::TypeVar(_),
                    ..
                }) => return None,
                None => {}
            },
            // JLS 6.5.5.2: the qualifier of `Q.Id` is itself a type name, so
            // a member type in scope starts it, as `Ingredient` does in
            // `permits Ingredient.Item` inside the class declaring it, and a
            // type variable in scope selects from its bound.
            Some((head, rest)) => {
                match qualifier_head(db, file_import_map, enclosing_class_path, head.as_str()) {
                    // The member type shadows every type of its name the
                    // file imports, so a member it lacks names nothing.
                    Some(QualifierHead::Member(start)) => {
                        let view = vlie_def::ClassViewKey::of_file(db, file_import_map.file);
                        return rest.iter().chain([name]).try_fold(start, |owner, segment| {
                            match vlie_def::resolve_nested_type_in(
                                db,
                                view,
                                owner,
                                segment.as_str(),
                            ) {
                                vlie_def::NestedLookup::Declared(id)
                                | vlie_def::NestedLookup::Inherited { type_id: id, .. } => Some(id),
                                vlie_def::NestedLookup::Absent => None,
                            }
                        });
                    }
                    // The type variable shadows every type of its name the
                    // file imports or an outer class declares, so a member
                    // its bounds lack names nothing.
                    Some(QualifierHead::TypeVar {
                        depth,
                        type_var,
                        bounds,
                    }) => {
                        if visiting.contains(&type_var) {
                            return None;
                        }
                        visiting.push(type_var);
                        let found = bound_static_member_type(
                            db,
                            file_import_map,
                            TypeVarScope {
                                class_path: &enclosing_class_path[..depth],
                                method_params: &[],
                            },
                            &bounds,
                            rest,
                            name,
                            visiting,
                        );
                        visiting.pop();
                        return found;
                    }
                    None => {}
                }
            }
        }
    }
    resolve_type_ref_to_id(db, file_import_map, type_ref)
}

/// `type_ref` as the source class `owner` writes it: through the imports of
/// `owner`'s own file, with the member types `owner` and its enclosing
/// classes declare or inherit in scope first (JLS 6.4.1). A check walking a
/// hierarchy reads each class's supertypes and signatures this way, because
/// a supertype in another file resolves its names in that file, and the
/// current file's imports alone would miss a shadowing member type there.
/// `None` for a class-file `owner`, whose types arrive resolved.
pub fn resolve_type_ref_in_class<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    type_ref: &TypeRef,
) -> Option<TypeId<'db>> {
    let vlie_salsa::DeclOrigin::Source(file) = owner.origin(db) else {
        return None;
    };
    let source_file = db.lookup_file(file)?;
    let file_import_map = crate::import_map::file_import_map(db, source_file);
    resolve_type_ref_to_id_in_class_scope(db, &file_import_map, type_ref, &owner.fqn(db).class_path)
}

/// `type_ref`, a type the Java class `owner` names in its own `extends`,
/// `implements` or `permits` clause, resolved in the scope that clause sits
/// in: the classes enclosing `owner` and the compilation unit, but not
/// `owner`'s own member types, whose scope is its body (JLS 6.3, 8.1.4), so
/// `class X extends D { class D {} }` extends the top-level `D`. `None` for a
/// class-file `owner`, whose supertypes arrive resolved.
pub fn resolve_supertype_ref<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    type_ref: &TypeRef,
) -> Option<TypeId<'db>> {
    let vlie_salsa::DeclOrigin::Source(file) = owner.origin(db) else {
        return None;
    };
    let source_file = db.lookup_file(file)?;
    let file_import_map = crate::import_map::file_import_map(db, source_file);
    let class_path = &owner.fqn(db).class_path;
    let enclosing = &class_path[..class_path.len().saturating_sub(1)];
    resolve_type_ref_to_id_in_class_scope(db, &file_import_map, type_ref, enclosing)
}

/// Resolve a source signature in its declaring class, then read the binary
/// name through the calling compilation's platform.
pub fn resolve_type_ref_in_class_in<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    owner: TypeId<'db>,
    type_ref: &TypeRef,
) -> Option<TypeId<'db>> {
    resolve_type_ref_in_class(db, owner, type_ref)
        .map(|tid| vlie_def::canonical_in_view(db, view, tid))
}

/// Resolve a source supertype in its enclosing scope for a specific reader.
pub fn resolve_supertype_ref_in<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    owner: TypeId<'db>,
    type_ref: &TypeRef,
) -> Option<TypeId<'db>> {
    resolve_supertype_ref(db, owner, type_ref).map(|tid| vlie_def::canonical_in_view(db, view, tid))
}

/// What the first name of a qualified type name `T.Member` denotes in the
/// scope of a class along an enclosing class path.
enum QualifierHead<'db> {
    /// A member type a class declares or inherits.
    Member(TypeId<'db>),
    /// A type parameter of the class `depth` classes down the path.
    TypeVar {
        depth: usize,
        type_var: VisitingTypeVar<'db>,
        bounds: Box<[TypeRef]>,
    },
}

/// What `head` denotes along `enclosing_class_path`, by
/// [`innermost_class_scope_name`]. `None` when no class has a type of the
/// name, or the innermost that has member types of the name inherits two
/// (JLS 8.5).
fn qualifier_head<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    enclosing_class_path: &[smol_str::SmolStr],
    head: &str,
) -> Option<QualifierHead<'db>> {
    let found = innermost_class_scope_name(db, file_import_map, enclosing_class_path, head)?;
    match found.denotes {
        ClassScopeDenotes::Members(members) => match members.as_slice() {
            [only] => Some(QualifierHead::Member(*only)),
            _ => None,
        },
        ClassScopeDenotes::TypeVar(tp) => Some(QualifierHead::TypeVar {
            depth: found.depth,
            type_var: (Some(found.class), tp.name),
            bounds: tp.bounds,
        }),
    }
}

/// A type a simple type name denotes in the scope of one class along an
/// enclosing class path.
struct ClassScopeName<'db> {
    /// The class's depth along the path: the length of its own class path.
    depth: usize,
    /// The class.
    class: TypeId<'db>,
    /// What the name denotes there.
    denotes: ClassScopeDenotes<'db>,
}

/// What a simple type name denotes in the scope of a class.
enum ClassScopeDenotes<'db> {
    /// The member type the class declares, or the member types it inherits,
    /// two or more when the name is ambiguous (JLS 8.5). Never empty.
    Members(SmallVec<[TypeId<'db>; 1]>),
    /// A type parameter of the class.
    TypeVar(vlie_def::TypeParamDecl),
}

/// What the simple type name `name` denotes along `enclosing_class_path`,
/// innermost class first (JLS 6.4.1), as javac's `Resolve.findType` reads
/// the scopes: in each class a member type it declares shadows its type
/// parameter of the name, which shadows a member type it inherits, and the
/// first class with any of them shadows every type of the name an outer
/// class has. So `class C<T> { static class T {} }` names the class `C.T`
/// by `T` in its body, and `class C<T> extends S`, with `S` declaring a
/// member `T`, names the type variable.
fn innermost_class_scope_name<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    enclosing_class_path: &[smol_str::SmolStr],
    name: &str,
) -> Option<ClassScopeName<'db>> {
    let view = vlie_def::ClassViewKey::of_file(db, file_import_map.file);
    for depth in (1..=enclosing_class_path.len()).rev() {
        let class = class_on_path(db, file_import_map, &enclosing_class_path[..depth]);
        let found = |denotes| {
            Some(ClassScopeName {
                depth,
                class,
                denotes,
            })
        };
        if let Some(declared) = vlie_def::declared_nested_type_id_in(db, view, class, name) {
            return found(ClassScopeDenotes::Members(SmallVec::from_elem(declared, 1)));
        }
        let decl = vlie_def::type_decl_in(db, view, class);
        if let Some(tp) = decl
            .type_params(db)
            .iter()
            .find(|tp| tp.name.as_str() == name)
        {
            return found(ClassScopeDenotes::TypeVar(tp.clone()));
        }
        let inherited = vlie_def::inherited_nested_types_in(db, view, class, name);
        if !inherited.is_empty() {
            return found(ClassScopeDenotes::Members(
                inherited.into_iter().map(|(t, _)| t).collect(),
            ));
        }
    }
    None
}

/// The source class of `file_import_map`'s file whose class path is
/// `class_path`.
pub fn class_on_path<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    class_path: &[smol_str::SmolStr],
) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::Source(file_import_map.file),
        vlie_salsa::FqName::new(
            package_name(file_import_map),
            class_path.iter().cloned().collect(),
        ),
    )
}

/// Whether the source class `class_path` names in `file_import_map`'s file
/// inherits a member type `name` (JLS 8.5), which in the class's body
/// shadows a type variable of the name an enclosing declaration declares.
pub fn class_inherits_member_type<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    class_path: &[smol_str::SmolStr],
    name: &str,
) -> bool {
    if class_path.is_empty() {
        return false;
    }
    let view = vlie_def::ClassViewKey::of_file(db, file_import_map.file);
    let class = class_on_path(db, file_import_map, class_path);
    !vlie_def::inherited_nested_types_in(db, view, class, name).is_empty()
}

/// The static member type `rest.name` selected from a type variable whose
/// bounds are `bounds`, written in the class `enclosing_class_path` names
/// (JLS 4.4, 6.5.5.2): of the first bound that has it. A method's or a
/// constructor's type variable, which no class path reaches, selects its
/// member types here, with `method_params` the type parameters of the
/// method or constructor declaring it, which a bound such as `U extends T`
/// can name; empty for a class's type variable.
pub fn type_var_member_type<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    enclosing_class_path: &[smol_str::SmolStr],
    method_params: &[vlie_def::TypeParam],
    bounds: &[TypeRef],
    rest: &[vlie_def::Name],
    name: &vlie_def::Name,
) -> Option<TypeId<'db>> {
    bound_static_member_type(
        db,
        file_import_map,
        TypeVarScope {
            class_path: enclosing_class_path,
            method_params,
        },
        bounds,
        rest,
        name,
        &[],
    )
}

/// Where a type variable's bounds are written: the class path they resolve
/// against and the type parameters of the method or constructor declaring
/// the variable, empty for a class's.
#[derive(Copy, Clone)]
struct TypeVarScope<'a> {
    class_path: &'a [smol_str::SmolStr],
    method_params: &'a [vlie_def::TypeParam],
}

/// The type variable the bound `bound`, written in `scope`, names by its
/// simple name, as the key the recursion guard tracks it by, the scope its
/// own bounds are written in, and those bounds: a type parameter of the
/// declaring method first, then one an enclosing class declares where no
/// member type of the name shadows it.
fn bound_type_var<'db, 'a>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    scope: TypeVarScope<'a>,
    bound: &TypeRef,
) -> Option<(VisitingTypeVar<'db>, TypeVarScope<'a>, Box<[TypeRef]>)> {
    let TypeRef::Named {
        qualifier, name, ..
    } = bound.unannotated()
    else {
        return None;
    };
    if !qualifier.is_empty() {
        return None;
    }
    if let Some(tp) = scope
        .method_params
        .iter()
        .find(|tp| tp.name.as_str() == name.as_str())
    {
        return Some(((None, tp.name.clone()), scope, tp.bounds.clone()));
    }
    let found = innermost_class_scope_name(db, file_import_map, scope.class_path, name.as_str())?;
    let ClassScopeDenotes::TypeVar(tp) = found.denotes else {
        return None;
    };
    let outer = TypeVarScope {
        class_path: &scope.class_path[..found.depth],
        method_params: &[],
    };
    Some(((Some(found.class), tp.name), outer, tp.bounds))
}

/// The class and interface types a type variable with `bounds`, written in
/// `scope`, has members of (JLS 4.4, 4.9), in the order javac reads them:
/// each bound of an intersection `A & B` in turn, and in place of a bound
/// that is itself a type variable, that variable's own bounds. A worklist
/// with a guard on the variables already read ends a cycle such as
/// `class C<T extends U, U extends T>`.
fn bound_class_ids<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    scope: TypeVarScope<'_>,
    bounds: &[TypeRef],
    reading: &[VisitingTypeVar<'db>],
) -> Vec<TypeId<'db>> {
    fn each_bound<'a, 'b>(
        scope: TypeVarScope<'a>,
        bounds: &'b [TypeRef],
    ) -> impl DoubleEndedIterator<Item = (TypeVarScope<'a>, &'b TypeRef)> {
        bounds
            .iter()
            .flat_map(|bound| match bound {
                TypeRef::Intersection(parts) => parts.iter().collect::<Vec<_>>(),
                bound => vec![bound],
            })
            .map(move |bound| (scope, bound))
    }
    let mut found = Vec::new();
    let mut visiting: Vec<VisitingTypeVar<'db>> = reading.to_vec();
    // Each entry owns the bounds it still has to read, last first.
    let mut work: Vec<(TypeVarScope<'_>, TypeRef)> = each_bound(scope, bounds)
        .map(|(scope, bound)| (scope, bound.clone()))
        .collect();
    work.reverse();
    while let Some((scope, bound)) = work.pop() {
        if let Some((var, var_scope, var_bounds)) =
            bound_type_var(db, file_import_map, scope, &bound)
        {
            if visiting.contains(&var) {
                continue;
            }
            visiting.push(var);
            let start = work.len();
            work.extend(
                each_bound(var_scope, &var_bounds).map(|(scope, bound)| (scope, bound.clone())),
            );
            work[start..].reverse();
            continue;
        }
        if let Some(tid) = resolve_in_class_scope(
            db,
            file_import_map,
            &bound,
            scope.class_path,
            &mut visiting.clone(),
        ) {
            found.push(tid);
        }
    }
    found
}

/// The static member type `rest.name` of the first of `bounds`, the bounds
/// of a type variable written in `scope`, that has it, each bound of an
/// intersection `A & B` in its order. A static member type includes member
/// interfaces, enums, records and annotation interfaces. A bound that is
/// itself a type variable, `U extends T`, offers the member types of its own
/// bounds (JLS 4.9).
fn bound_static_member_type<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    scope: TypeVarScope<'_>,
    bounds: &[TypeRef],
    rest: &[vlie_def::Name],
    name: &vlie_def::Name,
    visiting: &[VisitingTypeVar<'db>],
) -> Option<TypeId<'db>> {
    let view = vlie_def::ClassViewKey::of_file(db, file_import_map.file);
    let nested = |owner, segment: &vlie_def::Name| match vlie_def::resolve_nested_type_in(
        db,
        view,
        owner,
        segment.as_str(),
    ) {
        vlie_def::NestedLookup::Declared(id)
        | vlie_def::NestedLookup::Inherited { type_id: id, .. } => Some(id),
        vlie_def::NestedLookup::Absent => None,
    };
    for bound_tid in bound_class_ids(db, file_import_map, scope, bounds, visiting) {
        let mut segments = rest.iter().chain([name]);
        let Some(first_child) = segments.next().and_then(|first| nested(bound_tid, first)) else {
            continue;
        };
        let child_decl = vlie_def::type_decl_in(db, view, first_child);
        let is_static_member = matches!(
            child_decl.kind(db),
            vlie_def::DeclKind::Interface
                | vlie_def::DeclKind::FunInterface
                | vlie_def::DeclKind::Enum
                | vlie_def::DeclKind::Record
                | vlie_def::DeclKind::AnnotationDecl
        ) || child_decl
            .modifiers(db)
            .contains(vlie_def::Modifiers::STATIC);
        if !is_static_member {
            continue;
        }
        if let Some(walked) = segments.try_fold(first_child, &nested) {
            return Some(walked);
        }
    }
    None
}

/// The namespace a selection `T.name` reads `name` in: `T.name(..)` names a
/// method (JLS 15.12), any other selection a field or a member type (JLS 6.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberUse {
    Invocation,
    Access,
}

/// Whether a type variable with `bounds`, written in the class
/// `enclosing_class_path` names, has a member `name` for the selection
/// `member_use`, declared or inherited by one of its bounds (JLS 4.9, 15.11). `method_params` is as for [`type_var_member_type`].
pub fn type_var_offers_member<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    enclosing_class_path: &[smol_str::SmolStr],
    method_params: &[vlie_def::TypeParam],
    bounds: &[TypeRef],
    name: &str,
    member_use: MemberUse,
) -> bool {
    let classes = bound_class_ids(
        db,
        file_import_map,
        TypeVarScope {
            class_path: enclosing_class_path,
            method_params,
        },
        bounds,
        &[],
    );
    let sole_bound = classes.len() == 1;
    classes.into_iter().any(|bound| {
        bound_offers_member(
            db,
            bound,
            name,
            member_use,
            file_import_map.file,
            sole_bound,
        )
    })
}

/// Whether `bound`, one of the class and interface bounds of a type variable,
/// has a member `name` the variable selects (JLS 4.9, 15.11): for an
/// invocation a method, otherwise a field or a member type, that `bound`
/// declares or inherits. A private member is no member of a type variable.
/// The static methods of an interface belong to it alone (JLS 8.4.8), so a
/// variable with more bounds than `bound` (`sole_bound` false) does not
/// select them.
pub fn bound_offers_member<'db>(
    db: &'db dyn Db,
    bound: TypeId<'db>,
    name: &str,
    member_use: MemberUse,
    from_file: vlie_salsa::FileId,
    sole_bound: bool,
) -> bool {
    let invoked = member_use == MemberUse::Invocation;
    let view = vlie_def::ClassViewKey::of_file(db, from_file);
    if !invoked
        && vlie_def::resolve_nested_type_in(db, view, bound, name)
            .type_id()
            .is_some_and(|nested| {
                vlie_def::type_decl(db, nested).visibility(db) != vlie_def::Visibility::Private
            })
    {
        return true;
    }
    crate::members_over_type_closure(db, bound, name, from_file)
        .iter()
        .any(|found| {
            let crate::ResolvedName::Member {
                owner,
                member_index,
            } = found
            else {
                return false;
            };
            vlie_def::type_decl(db, *owner)
                .member(db, *member_index)
                .is_some_and(|member| {
                    member.visibility != vlie_def::Visibility::Private
                        && matches!(member.kind, vlie_def::MemberDeclKind::Method { .. }) == invoked
                        && (sole_bound || crate::is_inherited(db, *owner, &member))
                })
        })
}

/// The dotted package of the file `file_import_map` resolves names in, empty
/// for the unnamed package.
fn package_name(file_import_map: &FileImportMap<'_>) -> SmolStr {
    let Some(package) = &file_import_map.package else {
        return SmolStr::default();
    };
    let mut dotted = String::new();
    for (i, segment) in package.segments().iter().enumerate() {
        if i > 0 {
            dotted.push('.');
        }
        dotted.push_str(segment.as_str());
    }
    dotted.into()
}

/// Whether the simple type name `name` along `enclosing_class_path` names
/// two different member types the innermost class that has a type of the
/// name inherits (JLS 8.5), so a use of it is ambiguous (`ref.ambiguous`,
/// J06003). A type variable of the name shadows them, so it is never
/// ambiguous.
pub fn enclosing_member_type_is_ambiguous<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    enclosing_class_path: &[smol_str::SmolStr],
    name: &str,
) -> bool {
    matches!(
        innermost_class_scope_name(db, file_import_map, enclosing_class_path, name),
        Some(ClassScopeName {
            denotes: ClassScopeDenotes::Members(members),
            ..
        }) if members.len() > 1
    )
}

/// Resolve a `TypeRef` to a `TypeId` using the file import map and workspace index.
///
/// A name resolves to its class and a function type to the `FunctionN` it is.
/// All other variants (primitives, arrays, wildcards) return `None` — these need type
/// inference to produce a `TypeId`.
pub fn resolve_type_ref_to_id<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &TypeRef,
) -> Option<TypeId<'db>> {
    resolve_type_ref_to_id_with(
        db,
        file_import_map,
        type_ref,
        vlie_def::resolve_nested_type_in,
    )
}

/// The nested-member lookup used by the file import tiers.
pub(crate) type NestedLookupFn<'db> =
    fn(&'db dyn Db, vlie_def::ClassViewKey<'db>, TypeId<'db>, &str) -> vlie_def::NestedLookup<'db>;

pub(crate) fn resolve_type_ref_to_id_with<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &TypeRef,
    nested: NestedLookupFn<'db>,
) -> Option<TypeId<'db>> {
    if let Some(TypeRef::Named { name, .. }) = type_ref.function_class() {
        return vlie_def::kotlin_builtin_type_id_from(db, file_import_map.file, name.as_str());
    }
    let type_ref = type_ref.unannotated();
    let TypeRef::Named {
        qualifier, name, ..
    } = type_ref
    else {
        return None;
    };

    let name_str = name.as_str();
    if name_str.is_empty() {
        return None;
    }

    if let Some(aliased) = vlie_def::expand_type_alias(db, file_import_map.file, type_ref) {
        return resolve_type_ref_to_id_with(db, file_import_map, &aliased, nested);
    }

    // Qualified path: `qualifier.Name` — try as package + class name directly
    // (source types first, then the classpath lazily).
    if !qualifier.is_empty() {
        let pkg = qualifier
            .iter()
            .map(|n| n.as_str())
            .collect::<Vec<_>>()
            .join(".");
        if let Some(tid) = vlie_def::resolve_type_id_from(db, file_import_map.file, &pkg, name_str)
        {
            return Some(tid);
        }

        // `qualifier` may itself name a type reached only through an import,
        // not a package (`new ThreadPoolExecutor.CallerRunsPolicy()`, where
        // `ThreadPoolExecutor` is `java.util.concurrent.ThreadPoolExecutor`
        // via an ordinary single-type import, not a package prefix). Resolve
        // its first segment through the *same* import-aware machinery this
        // function itself provides, then walk the rest as a nested-type
        // chain — the qualifier-is-a-package guess above can never see this
        // shape at all.
        let qualifier_head = TypeRef::named([], qualifier[0].clone());
        if let Some(mut current) =
            resolve_type_ref_to_id_with(db, file_import_map, &qualifier_head, nested)
        {
            let view = vlie_def::ClassViewKey::of_file(db, file_import_map.file);
            let mut resolved = true;
            for seg in qualifier[1..].iter().chain([name]) {
                match nested(db, view, current, seg.as_str()) {
                    vlie_def::NestedLookup::Declared(child) => current = child,
                    vlie_def::NestedLookup::Inherited { type_id, .. } => current = type_id,
                    vlie_def::NestedLookup::Absent => {
                        resolved = false;
                        break;
                    }
                }
            }
            if resolved {
                return Some(current);
            }
        }

        // Last resort: the fully dotted path is itself a static-import-style
        // nested chain rooted at a top-level type (`import a.b.Outer.Inner`'s
        // own split-walk), for a qualifier this file never imports as a
        // standalone type.
        let full_path: Vec<Name> = qualifier.iter().cloned().chain([name.clone()]).collect();
        if let Some((tid, _)) = crate::import_map::walk_nested_type_path_with(
            db,
            &full_path,
            file_import_map.file,
            false,
            nested,
        ) {
            return Some(tid);
        }
        return None;
    }

    // Unqualified: check explicit imports first, then same-package, then star imports.
    if let Some(targets) = file_import_map.explicit.get(name_str) {
        for t in targets.iter() {
            if let ImportTarget::Type(type_id) = t {
                return Some(*type_id);
            }
        }
    }

    let from_pkg_str = file_import_map
        .package
        .as_ref()
        .map(|pkg| {
            pkg.segments()
                .iter()
                .map(|n| n.as_str())
                .collect::<Vec<_>>()
                .join(".")
        })
        .unwrap_or_default();
    if let Some(type_id) =
        vlie_def::resolve_type_id_from(db, file_import_map.file, &from_pkg_str, name_str)
    {
        return Some(type_id);
    }

    // Kotlin builtin types (`Int`, `String`, `List`, …). Checked after explicit
    // imports and same-package source types (so a user type shadowing a builtin
    // name still wins) but **before** the default star imports — otherwise
    // Kotlin's implicit `java.lang.*` star would resolve `String` to
    // `java.lang.String`, splitting its identity from the `kotlin.String` a
    // literal is typed to. The lookup itself prefers the real
    // classpath declaration and falls back to the hand-modeled stand-in only
    // when no kotlin-stdlib is present, so this ordering no longer costs a
    // Kotlin file its core types' members.
    if file_import_map.language.is_kotlin()
        && let Some(id) = vlie_def::kotlin_builtin_type_id_from(db, file_import_map.file, name_str)
    {
        return Some(id);
    }

    // JLS 6.4.1: no on-demand import shadows another, so the tier answers only
    // when every type it makes visible under the name is the same one; two
    // different ones leave the name unresolved, and the use reports `J06003`.
    match on_demand_types_with(db, file_import_map, name_str, nested).as_slice() {
        [only] => Some(*only),
        _ => None,
    }
}

/// Every type the on-demand tier makes visible under the simple name
/// `name_str`: the accessible top-level types of each imported package, the
/// implicit `java.lang` among them, and the member types of each
/// static-import-on-demand owner, once each, in import order.
///
/// Java collects the whole tier, because two different types here make a
/// use of the name ambiguous (JLS 7.5.2); Kotlin keeps the first, because its
/// default imports are ordered by priority.
pub fn on_demand_types<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    name_str: &str,
) -> SmallVec<[TypeId<'db>; 1]> {
    on_demand_types_with(
        db,
        file_import_map,
        name_str,
        vlie_def::resolve_nested_type_in,
    )
}

fn on_demand_types_with<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    name_str: &str,
    nested: NestedLookupFn<'db>,
) -> SmallVec<[TypeId<'db>; 1]> {
    let view = vlie_def::ClassViewKey::of_file(db, file_import_map.file);
    let from_pkg_str = file_import_map
        .package
        .as_ref()
        .map(|pkg| {
            pkg.segments()
                .iter()
                .map(|n| n.as_str())
                .collect::<Vec<_>>()
                .join(".")
        })
        .unwrap_or_default();
    let java = file_import_map.language == vlie_common::Language::Java;
    let mut found: SmallVec<[TypeId<'db>; 1]> = SmallVec::new();
    let add = |type_id: TypeId<'db>, found: &mut SmallVec<[TypeId<'db>; 1]>| {
        if !found.contains(&type_id) {
            found.push(type_id);
        }
        !java
    };
    // A module import never shadows a type-import-on-demand (JLS 6.4.1), so
    // its tier is searched only when the on-demand tier has no answer.
    let tiers: [&[StarImport<'db>]; 2] = [
        &file_import_map.on_demand,
        &file_import_map.module_on_demand,
    ];
    for star in tiers
        .into_iter()
        .enumerate()
        .flat_map(|(i, tier)| tier.iter().map(move |star| (i, star)))
    {
        let (tier, star) = star;
        if tier == 1 && !found.is_empty() {
            break;
        }
        match &star.source {
            StarImportSource::Package(pkg) => {
                let pkg_str = pkg
                    .segments()
                    .iter()
                    .map(|n| n.as_str())
                    .collect::<Vec<_>>()
                    .join(".");
                if let Some(type_id) =
                    vlie_def::resolve_type_id_from(db, file_import_map.file, &pkg_str, name_str)
                {
                    // JLS §7.5.2 (Java-only): a type-import-on-demand
                    // introduces only the *accessible* top-level types of the
                    // package. A package-private type from a different
                    // package (e.g. the JDK-internal `java.io.FileSystem`) is
                    // not one of them — it must not shadow the real candidate
                    // a later star import in the same file would otherwise
                    // supply (`java.nio.file.FileSystem`, brought in by a
                    // subsequent `import java.nio.file.*`).
                    //
                    // Kotlin is deliberately excluded: `class_visibility_from_flags`
                    // (vlie-stubs) collapses Kotlin's module-scoped `internal`
                    // into this same `PackagePrivate` bucket for bytecode/builtins
                    // decoding (documented there — there is no JVM-level modifier
                    // for `internal`), so the package-equality check below would
                    // wrongly reject a real `internal` (or misclassified) star
                    // import candidate like `kotlin.IntArray`. Enforcing this for
                    // Kotlin needs `internal` modeled as its own visibility first.
                    let visible =
                        !java || vlie_def::is_importable_from_in(db, view, type_id, &from_pkg_str);
                    if visible && add(type_id, &mut found) {
                        return found;
                    }
                }
            }
            // `import Owner.*` brings in the member types `Owner` declares
            // (JLS 7.5.2), and `import static Owner.*` every static member
            // `Owner` declares or inherits, member types among them (JLS
            // 7.5.4). Either import brings in only the accessible ones.
            StarImportSource::Type(owner) | StarImportSource::Static(owner) => {
                let member = if matches!(star.source, StarImportSource::Static(_)) {
                    match nested(db, view, *owner, name_str) {
                        vlie_def::NestedLookup::Declared(id)
                        | vlie_def::NestedLookup::Inherited { type_id: id, .. } => Some(id),
                        vlie_def::NestedLookup::Absent => None,
                    }
                } else {
                    vlie_def::declared_nested_type_id_in(db, view, *owner, name_str)
                };
                if let Some(type_id) = member
                    && (!java || vlie_def::is_importable_from_in(db, view, type_id, &from_pkg_str))
                    && add(type_id, &mut found)
                {
                    return found;
                }
            }
        }
    }
    found
}

/// The DSL markers of `type_id`: the annotation classes on it or on one of
/// its supertypes that are themselves annotated with `@kotlin.DslMarker`.
/// Two receivers clash when they share one.
///
/// An annotation resolves in the file that declares the annotated class. A
/// class file names its annotations by their qualified names, and `from`,
/// the file the receivers are in, reads it. An annotation class nothing
/// declares is no marker.
#[salsa::tracked(returns(clone))]
pub fn dsl_markers_of<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::SourceFile,
    type_id: TypeId<'db>,
) -> Arc<[TypeId<'db>]> {
    let mut markers = Vec::new();
    let mut visited = vec![type_id];
    let mut next = 0;
    while let Some(&class) = visited.get(next) {
        next += 1;
        let decl = vlie_def::type_decl_from(db, from.file_id(db), class);
        let scope = declaring_file(db, class).unwrap_or(from);
        for annotation in decl.annotations(db).iter() {
            if let Some(marker) = annotation_class(db, scope, annotation)
                && !markers.contains(&marker)
                && is_dsl_marker(db, from, marker)
            {
                markers.push(marker);
            }
        }
        for supertype in decl
            .superclass(db)
            .into_iter()
            .chain(decl.interfaces(db).iter().copied())
        {
            if !visited.contains(&supertype) {
                visited.push(supertype);
            }
        }
    }
    markers.into()
}

/// Whether the annotation class `annotation` is itself annotated with
/// `@kotlin.DslMarker`, whatever name its file writes for that.
fn is_dsl_marker<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::SourceFile,
    annotation: TypeId<'db>,
) -> bool {
    let scope = declaring_file(db, annotation).unwrap_or(from);
    vlie_def::type_decl_from(db, from.file_id(db), annotation)
        .annotations(db)
        .iter()
        .any(|meta| match annotation_class(db, scope, meta) {
            Some(class) => {
                let fqn = class.fqn(db);
                fqn.package == "kotlin" && matches!(&*fqn.class_path, [name] if name == "DslMarker")
            }
            // Without a standard library the name is all there is.
            None => {
                meta.simple_name_is("DslMarker")
                    && meta.qualifier.as_deref().is_none_or(
                        |qualifier| matches!(qualifier, [package] if package.as_str() == "kotlin"),
                    )
            }
        })
}

/// The class `annotation`, written in or read for the file `scope`, names.
fn annotation_class<'db>(
    db: &'db dyn Db,
    scope: vlie_salsa::SourceFile,
    annotation: &vlie_def::Annotation,
) -> Option<TypeId<'db>> {
    let written = TypeRef::Named {
        qualifier: annotation.qualifier.clone().unwrap_or_default(),
        name: annotation.name.clone(),
        type_args: Box::default(),
        qualifier_args: Box::default(),
        nullable: vlie_types::Nullability::NotNull,
    };
    resolve_type_ref_to_id(db, &crate::file_import_map(db, scope), &written)
}

/// The source file that declares `class`.
fn declaring_file(db: &dyn Db, class: TypeId<'_>) -> Option<vlie_salsa::SourceFile> {
    match class.origin(db) {
        DeclOrigin::Source(file) => db.lookup_file(file),
        _ => None,
    }
}

fn member_modifiers(member: &MemberItem) -> Modifiers {
    match member {
        MemberItem::Method(f) => f.modifiers,
        MemberItem::Field(f) => f.modifiers,
        MemberItem::Property(p) => p.modifiers,
        // A static initializer runs in a static context (JLS 8.7).
        MemberItem::Initializer(i) if i.is_static => Modifiers::STATIC,
        MemberItem::Initializer(_) => Modifiers::EMPTY,
        MemberItem::Constructor(_)
        | MemberItem::EnumConstant(_)
        | MemberItem::Nested(_)
        | MemberItem::TypeAlias(_) => Modifiers::EMPTY,
    }
}

#[cfg(test)]
mod tests {
    use vlie_def::ItemLoc;
    use vlie_hir::{FunctionLoc, ImplicitReceiverKind};
    use vlie_salsa::TestDb;

    use super::*;
    use crate::import_map::file_import_map;
    use crate::resolve::resolve_name_in_body;
    use crate::types::{Namespace, ResolvedName};

    fn make_func(
        db: &TestDb,
        sf: vlie_salsa::SourceFile,
        top_level: u32,
        member: u32,
    ) -> FunctionLoc<'_> {
        FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            ItemLoc::top_level(top_level),
            member,
        )
    }

    #[test]
    fn dispatch_receiver_present_for_kotlin_method() {
        let (mut db, sf) = TestDb::single_kotlin("class Foo { fun test() {} }");
        db.seal_workspace();
        let func = make_func(&db, sf, 0, 0);
        let map = file_import_map(db.db(), sf);
        let receivers = compute_static_receivers(db.db(), &map, func);
        assert_eq!(receivers.len(), 1);
        assert_eq!(receivers[0].kind, ImplicitReceiverKind::Dispatch);
    }

    #[test]
    fn no_dispatch_receiver_for_static_java_method() {
        let (mut db, sf) = TestDb::single_java("class Foo { static void test() {} }");
        db.seal_workspace();
        let func = make_func(&db, sf, 0, 0);
        let map = file_import_map(db.db(), sf);
        let receivers = compute_static_receivers(db.db(), &map, func);
        assert!(
            receivers
                .iter()
                .all(|r| r.kind != ImplicitReceiverKind::Dispatch),
            "static method must not have a dispatch receiver"
        );
    }

    #[test]
    fn resolve_type_ref_to_id_finds_class_in_same_package() {
        // This test directly exercises the same-package lookup path of resolve_type_ref_to_id.
        let mut db = TestDb::new();
        db.add_kotlin("package com.example\nclass Receiver");
        let (sf, _) = db.add_kotlin("package com.example\nfun placeholder() {}");
        db.seal_workspace();
        let map = file_import_map(db.db(), sf);
        let type_ref = TypeRef::Named {
            qualifier: Box::new([]),
            name: Name::new("Receiver"),
            type_args: Box::new([]),
            qualifier_args: Box::default(),
            nullable: vlie_types::Nullability::NotNull,
        };
        let result = resolve_type_ref_to_id(db.db(), &map, &type_ref);
        assert!(
            result.is_some(),
            "resolve_type_ref_to_id must find 'Receiver' in package 'com.example'"
        );
    }

    #[test]
    fn resolve_type_ref_to_id_finds_sibling_in_default_package() {
        // Regression for #258: when a file has no `package` declaration,
        // `file_import_map.package` is `None`. `resolve_type_ref_to_id` now
        // falls back to looking up the name under the empty default-package
        // string in that case, so two top-level classes in the same
        // default-package file resolve each other by simple name.
        let mut db = TestDb::new();
        let (sf, _) = db.add_java("class Box {} class A {}");
        db.seal_workspace();
        let map = file_import_map(db.db(), sf);
        let type_ref = TypeRef::Named {
            qualifier: Box::new([]),
            name: Name::new("Box"),
            type_args: Box::new([]),
            qualifier_args: Box::default(),
            nullable: vlie_types::Nullability::NotNull,
        };
        let result = resolve_type_ref_to_id(db.db(), &map, &type_ref);
        assert!(
            result.is_some(),
            "Box must resolve to its sibling declaration in the default package"
        );
    }

    #[test]
    fn resolve_type_ref_to_id_star_import_skips_inaccessible_same_named_type() {
        // JLS §7.5.2: a type-import-on-demand introduces only the
        // *accessible* top-level types of its package. Two star imports
        // whose packages both declare a type named `Target` — one
        // package-private, one public — must resolve the bare name to the
        // public one, never the inaccessible one earlier in the file's
        // import list. Regression for the real
        // `java.io.*` / `java.nio.file.*` collision on `FileSystem`
        // (`java.io.FileSystem` is JDK-internal and package-private): a bare
        // `FileSystem` in a file importing both packages must resolve to
        // `java.nio.file.FileSystem`, not silently pick up the inaccessible
        // `java.io` one and report two real methods as unresolved.
        let mut db = TestDb::new();
        db.add_java("package p; class Target {}");
        db.add_java("package q; public class Target { public void m() {} }");
        let (sf, _) = db.add_java("package r; import p.*; import q.*; class Use {}");
        db.seal_workspace();
        let map = file_import_map(db.db(), sf);
        let type_ref = TypeRef::Named {
            qualifier: Box::new([]),
            name: Name::new("Target"),
            type_args: Box::new([]),
            qualifier_args: Box::default(),
            nullable: vlie_types::Nullability::NotNull,
        };
        let result = resolve_type_ref_to_id(db.db(), &map, &type_ref);
        let resolved = result.expect("Target must resolve to the accessible candidate");
        assert_eq!(
            resolved.fqn(db.db()).package.as_str(),
            "q",
            "bare Target must resolve to the public q.Target, not the package-private p.Target"
        );
    }

    #[test]
    fn resolve_type_ref_to_id_finds_nested_type_through_qualifier_import() {
        // `new Outer.Inner()` — `qualifier` names a *type* (imported
        // ordinarily, not a package), which the plain package+name split
        // could never resolve. Regression test for the false J06007
        // `UnresolvedType` this produced on HikariCP's own
        // `new ThreadPoolExecutor.CallerRunsPolicy()`.
        let mut db = TestDb::new();
        db.add_java("package p; public class Outer { public static class Inner {} }");
        let (sf, _) = db.add_java("package q; import p.Outer; class Use {}");
        db.seal_workspace();
        let map = file_import_map(db.db(), sf);
        let type_ref = TypeRef::Named {
            qualifier: Box::new([Name::new("Outer")]),
            name: Name::new("Inner"),
            type_args: Box::new([]),
            qualifier_args: Box::default(),
            nullable: vlie_types::Nullability::NotNull,
        };
        let result = resolve_type_ref_to_id(db.db(), &map, &type_ref);
        assert!(
            result.is_some(),
            "Outer.Inner must resolve when Outer is reached through an ordinary import"
        );
    }

    #[test]
    fn resolve_type_ref_to_id_finds_nested_type_via_static_star_import() {
        // `import static Owner.*` (JLS 7.5.4) brings in every accessible
        // static member of `Owner`, including its static nested classes —
        // regression test for the false J06007 this produced on HikariCP's
        // own `new CustomDiscardPolicy()` (a nested class of `UtilityElf`,
        // reached via `import static ...UtilityElf.*`).
        let mut db = TestDb::new();
        db.add_java("package p; public class Owner { public static class Nested {} }");
        let (sf, _) = db.add_java("package q; import static p.Owner.*; class Use {}");
        db.seal_workspace();
        let map = file_import_map(db.db(), sf);
        let type_ref = TypeRef::Named {
            qualifier: Box::new([]),
            name: Name::new("Nested"),
            type_args: Box::new([]),
            qualifier_args: Box::default(),
            nullable: vlie_types::Nullability::NotNull,
        };
        let result = resolve_type_ref_to_id(db.db(), &map, &type_ref);
        assert!(
            result.is_some(),
            "Nested must resolve through a static-import-on-demand of its owner"
        );
    }

    #[test]
    fn on_demand_imports_resolve_a_name_as_the_supertype_resolver_does() {
        // `vlie-def` resolves supertype clauses without this crate's import
        // map, so both must agree on what an on-demand import brings in (JLS
        // 6.4.1, 7.5.2, 7.5.4): accessible member types, declared ones for a
        // type-import-on-demand and inherited ones too for a
        // static-import-on-demand, packages first, and nothing for a name two
        // imports supply. A package-private `java.lang` type is no second
        // supplier, since the implicit `import java.lang.*;` brings in only
        // accessible types too.
        let mut db = TestDb::new();
        db.add_java("package lib; public class Base { public interface Inherited {} }");
        db.add_java(
            "package lib; public class Sub extends Base { public interface Own {} \
             private interface Hidden {} interface PackageOnly {} public interface Twice {} \
             public interface Terminator {} }",
        );
        db.add_java("package lib.pkg; public interface Top {} interface Internal {}");
        db.add_java("package other; public class Twin { public interface Twice {} }");
        db.add_java("package java.lang; interface Terminator {}");
        let names = [
            "Own",
            "Inherited",
            "Hidden",
            "PackageOnly",
            "Twice",
            "Top",
            "Internal",
            "Terminator",
        ];
        let forms = [("Type", ""), ("Static", "static ")];
        let probes: Vec<_> = forms
            .iter()
            .flat_map(|form| names.iter().map(move |name| (*form, *name)))
            .map(|((form, keyword), name)| {
                let (sf, _) = db.add_java(&format!(
                    "package app; import {keyword}lib.Sub.*; import lib.pkg.*; \
                     import {keyword}other.Twin.*; class {form}{name} implements {name} {{}}"
                ));
                (form, name, sf)
            })
            .collect();
        db.seal_workspace();
        let db = db.db();
        for (form, name, sf) in probes {
            let map = file_import_map(db, sf);
            let from_imports = match on_demand_types(db, &map, name).as_slice() {
                [only] => Some(*only),
                _ => None,
            };
            let probe =
                vlie_def::workspace_type_index(db).lookup("app", &format!("{form}{name}"))[0];
            let from_supertype = vlie_def::type_decl(db, probe)
                .interfaces(db)
                .first()
                .copied();
            assert_eq!(from_supertype, from_imports, "{form} {name}");
            let expected = match form {
                "Static" => matches!(name, "Own" | "Inherited" | "Top" | "Terminator"),
                _ => matches!(name, "Own" | "Top" | "Terminator"),
            };
            assert_eq!(from_imports.is_some(), expected, "{form} {name}");
        }
    }

    #[test]
    fn extension_receiver_resolves_for_kotlin_extension_function() {
        // Previously broken: `kotlin_user_type` in the collector dropped bare unqualified
        // type names (like `TargetType`) because the parser emits them as direct IDENT
        // tokens without a KT_NAME_REF wrapper. Fixed in the same-branch commit that
        // added bare-IDENT handling to `kotlin_user_type`. This test guards the fix.
        let mut db = TestDb::new();
        db.add_kotlin("package com.example\nclass TargetType");
        let (sf, _) = db.add_kotlin("package com.example\nfun TargetType.extFun() {}");
        db.seal_workspace();
        let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
        let map = file_import_map(db.db(), sf);
        let receivers = compute_static_receivers(db.db(), &map, func);
        // No dispatch receiver (top-level extension function, not a class method).
        assert!(
            receivers
                .iter()
                .all(|r| r.kind != ImplicitReceiverKind::Dispatch),
            "top-level extension function must not have a dispatch receiver"
        );
        // Extension receiver must be present and resolve to TargetType.
        assert!(
            receivers
                .iter()
                .any(|r| r.kind == ImplicitReceiverKind::Extension),
            "extension function must have an extension receiver"
        );
    }

    #[test]
    fn dispatch_receiver_resolves_member_via_step2() {
        let (mut db, sf) = TestDb::single_kotlin("class Foo { val field: Int = 0; fun test() {} }");
        db.seal_workspace();
        let func = make_func(&db, sf, 0, 1); // member 0 = field, member 1 = test
        let bws = vlie_hir::function_body(db.db(), func);
        let map = file_import_map(db.db(), sf);

        let result = resolve_name_in_body(
            db.db(),
            &map,
            func,
            &bws,
            bws.scopes.root,
            "field",
            Namespace::Value,
            &crate::WrittenSupertypes,
        );
        assert!(
            matches!(result.first(), Some(ResolvedName::Member { .. })),
            "dispatch receiver step should resolve class member 'field', got {result:?}"
        );
    }

    #[test]
    fn no_receiver_for_top_level_function() {
        let (mut db, sf) = TestDb::single_kotlin("fun test() {}");
        db.seal_workspace();
        // Top-level function → Item::Function at index 0 → member_index irrelevant
        let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
        let map = file_import_map(db.db(), sf);
        let receivers = compute_static_receivers(db.db(), &map, func);
        assert!(receivers.is_empty(), "top-level function has no receivers");
    }

    #[test]
    fn dsl_markers_empty_for_unannotated_type() {
        let (mut db, sf) = TestDb::single_kotlin("class Plain");
        db.seal_workspace();
        let index = vlie_def::workspace_type_index(db.db());
        let type_id = index.lookup("", "Plain")[0];
        assert!(dsl_markers_of(db.db(), sf, type_id).is_empty());
    }

    #[test]
    fn a_class_has_the_dsl_markers_of_its_supertypes() {
        let (mut db, sf) = TestDb::single_kotlin(
            "@DslMarker annotation class Html\n\
             @Html open class Tag\n\
             class Div : Tag()\n\
             annotation class Other\n\
             @Other class Plain",
        );
        db.seal_workspace();
        let index = vlie_def::workspace_type_index(db.db());
        let class = |name: &str| index.lookup("", name)[0];
        let markers = |name: &str| dsl_markers_of(db.db(), sf, class(name));
        assert_eq!(*markers("Tag"), [class("Html")]);
        assert_eq!(*markers("Div"), [class("Html")]);
        assert!(markers("Plain").is_empty(), "@Other is no DSL marker");
    }

    #[test]
    fn resolve_type_ref_named_simple_resolves_via_same_package() {
        let mut db = TestDb::new();
        db.add_kotlin("package com.example\nclass Receiver");
        let (sf, _) = db.add_kotlin("package com.example\nclass User");
        db.seal_workspace();
        let map = file_import_map(db.db(), sf);
        let type_ref = TypeRef::Named {
            qualifier: Box::new([]),
            name: vlie_def::Name::new("Receiver"),
            type_args: Box::new([]),
            qualifier_args: Box::default(),
            nullable: vlie_types::Nullability::NotNull,
        };
        let result = resolve_type_ref_to_id(db.db(), &map, &type_ref);
        assert!(result.is_some(), "Receiver in same package should resolve");
    }

    #[test]
    fn resolve_type_ref_primitive_returns_none() {
        let (mut db, sf) = TestDb::single_kotlin("class Foo");
        db.seal_workspace();
        let map = file_import_map(db.db(), sf);
        let type_ref = TypeRef::Primitive(vlie_def::PrimitiveType::Int);
        let result = resolve_type_ref_to_id(db.db(), &map, &type_ref);
        assert!(
            result.is_none(),
            "primitive TypeRef cannot resolve to TypeId"
        );
    }

    /// `T.Z` written in `C`, a `Named` reference with the qualifier `T`.
    fn member_of_type_var(var: &str, member: &str) -> TypeRef {
        TypeRef::named([Name::new(var)], Name::new(member))
    }

    /// Two type variables whose bounds select a member of each other end the
    /// resolution, rather than reading each other's bounds without end.
    #[test]
    fn mutually_bounded_type_vars_resolve_no_member_type() {
        let (mut db, sf) =
            TestDb::single_java("class C<T extends U.X, U extends T.Y> { void m(T.Z z) {} }");
        db.seal_workspace();
        let map = file_import_map(db.db(), sf);
        let result = resolve_type_ref_to_id_in_class_scope(
            db.db(),
            &map,
            &member_of_type_var("T", "Z"),
            &[SmolStr::new("C")],
        );
        assert_eq!(result, None);
    }

    /// A type variable's static member type still resolves through its
    /// bound, which the recursion guard must not cut off.
    #[test]
    fn type_var_member_type_resolves_through_its_bound() {
        let (mut db, sf) = TestDb::single_java(
            "class Base { static class Z {} } class C<T extends Base> { void m(T.Z z) {} }",
        );
        db.seal_workspace();
        let map = file_import_map(db.db(), sf);
        let result = resolve_type_ref_to_id_in_class_scope(
            db.db(),
            &map,
            &member_of_type_var("T", "Z"),
            &[SmolStr::new("C")],
        )
        .expect("T.Z resolves to Base.Z");
        assert_eq!(result.fqn(db.db()).class_path.as_ref(), ["Base", "Z"]);
    }

    /// `member` selected from `var` inside `class_path` of `source`, as
    /// the class path of the resolved type.
    fn selected_in(
        source: &str,
        class_path: &[&str],
        var: &str,
        member: &str,
    ) -> Option<Vec<String>> {
        let (mut db, sf) = TestDb::single_java(source);
        db.seal_workspace();
        let map = file_import_map(db.db(), sf);
        let path: Vec<SmolStr> = class_path.iter().map(|s| SmolStr::new(*s)).collect();
        resolve_type_ref_to_id_in_class_scope(
            db.db(),
            &map,
            &member_of_type_var(var, member),
            &path,
        )
        .map(|id| {
            id.fqn(db.db())
                .class_path
                .iter()
                .map(|s| s.to_string())
                .collect()
        })
    }

    /// A class's type variable shadows an outer class's member type and a
    /// top-level type of its name, so `T.Q` selects from `T`'s bound and
    /// names nothing the bound lacks, as javac reports `cant.resolve` for
    /// it; the class's own member type `T` shadows its type variable in the
    /// body (JLS 6.4.1).
    #[test]
    fn a_type_variable_shadows_outer_types_of_its_name_but_not_its_class_members() {
        let outer_member = "class Base { static class Z {} }\n\
                            class O {\n\
                                static class T { static class Q {} static class Z {} }\n\
                                static class C<T extends Base> { }\n\
                            }\n";
        assert_eq!(selected_in(outer_member, &["O", "C"], "T", "Q"), None);
        assert_eq!(
            selected_in(outer_member, &["O", "C"], "T", "Z"),
            Some(vec!["Base".to_string(), "Z".to_string()])
        );
        let top_level =
            "class Base {}\nclass T { static class Q {} }\nclass C<T extends Base> {}\n";
        assert_eq!(selected_in(top_level, &["C"], "T", "Q"), None);
        let own_member =
            "class Base {}\nclass C<T extends Base> { static class T { static class Q {} } }\n";
        assert_eq!(
            selected_in(own_member, &["C"], "T", "Q"),
            Some(vec!["C".to_string(), "T".to_string(), "Q".to_string()])
        );
        // The class's type variable shadows a member type the class only
        // inherits, so `T.Z` is `Base.Z` and `T.Q` names nothing, as javac
        // reports `cant.resolve.location` in `Base` for it.
        let inherited_member = "class Base { static class Z {} }\n\
                                class S { static class T { static class Q {} } }\n\
                                class C<T extends Base> extends S {}\n";
        assert_eq!(selected_in(inherited_member, &["C"], "T", "Q"), None);
        assert_eq!(
            selected_in(inherited_member, &["C"], "T", "Z"),
            Some(vec!["Base".to_string(), "Z".to_string()])
        );
    }

    /// A member type that shadows a type of its name the file declares
    /// stands for that name even when it lacks the selected member, so
    /// `T.Z` names nothing rather than the top-level `T.Z`, as javac reports
    /// `cant.resolve.location` in `C.T`.
    #[test]
    fn a_member_type_lacking_the_selected_member_names_nothing() {
        let source = "class T { static class Z {} }\n\
                      class C { static class T {} }\n";
        assert_eq!(selected_in(source, &["C"], "T", "Z"), None);
    }

    /// A type variable bounded by another type variable selects the member
    /// types of that variable's bounds (JLS 4.9).
    #[test]
    fn a_type_variable_bounded_by_a_type_variable_selects_through_its_bounds() {
        let source = "class Base { static class Z {} }\n\
                      class C<T extends Base, U extends T> {}\n";
        assert_eq!(
            selected_in(source, &["C"], "U", "Z"),
            Some(vec!["Base".to_string(), "Z".to_string()])
        );
    }

    /// A method's type variable bounded by another of the method's type
    /// variables selects through that variable's bounds.
    #[test]
    fn a_method_type_variable_bounded_by_a_sibling_selects_through_its_bounds() {
        let (mut db, sf) = TestDb::single_java("class Base { static class Z {} }\nclass C {}\n");
        db.seal_workspace();
        let map = file_import_map(db.db(), sf);
        let named = |name: &str| TypeRef::named([], Name::new(name));
        let param = |name: &str, bound: TypeRef| vlie_def::TypeParam {
            name: Name::new(name),
            bounds: Box::new([bound]),
            variance: vlie_def::Variance::Invariant,
            is_reified: false,
            annotations: Box::new([]),
        };
        let method_params = [param("T", named("Base")), param("U", named("T"))];
        let result = type_var_member_type(
            db.db(),
            &map,
            &[SmolStr::new("C")],
            &method_params,
            &method_params[1].bounds,
            &[],
            &Name::new("Z"),
        )
        .expect("U.Z resolves to Base.Z");
        assert_eq!(result.fqn(db.db()).class_path.as_ref(), ["Base", "Z"]);
    }

    /// The simple name `name` written in `class_path` of `source`, as the
    /// class path of the type it resolves to.
    fn simple_name_in(source: &str, class_path: &[&str], name: &str) -> Option<Vec<String>> {
        let (mut db, sf) = TestDb::single_java(source);
        db.seal_workspace();
        let map = file_import_map(db.db(), sf);
        let path: Vec<SmolStr> = class_path.iter().map(|s| SmolStr::new(*s)).collect();
        let type_ref = TypeRef::named([], Name::new(name));
        resolve_type_ref_to_id_in_class_scope(db.db(), &map, &type_ref, &path).map(|id| {
            id.fqn(db.db())
                .class_path
                .iter()
                .map(|s| s.to_string())
                .collect()
        })
    }

    /// In each class a member type it declares shadows its type parameter of
    /// the name, which shadows a member type it inherits and every type of
    /// the name outside the class, as javac's `Resolve.findType` reads them.
    #[test]
    fn a_simple_type_name_reads_declared_members_then_type_params_then_inherited_members() {
        let declared = "class C<T> { static class T {} }\n";
        assert_eq!(
            simple_name_in(declared, &["C"], "T"),
            Some(vec!["C".to_string(), "T".to_string()])
        );
        let inherited = "class S { static class T {} }\nclass C<T> extends S {}\n";
        assert_eq!(simple_name_in(inherited, &["C"], "T"), None);
        let inherited_interface = "interface S { class T {} }\nclass C<T> implements S {}\n";
        assert_eq!(simple_name_in(inherited_interface, &["C"], "T"), None);
        let top_level = "class T {}\nclass C<T> {}\n";
        assert_eq!(simple_name_in(top_level, &["C"], "T"), None);
        // An inner class's inherited member type shadows the outer class's
        // type variable.
        let inner = "class S { static class T {} }\nclass O<T> { class I extends S {} }\n";
        assert_eq!(
            simple_name_in(inner, &["O", "I"], "T"),
            Some(vec!["S".to_string(), "T".to_string()])
        );
    }

    /// Each bound of an intersection `A & B` offers its member types.
    #[test]
    fn a_type_variable_selects_from_every_bound_of_an_intersection() {
        let source = "interface A {}\ninterface B { interface Q {} }\n\
                      class C<T extends A & B> {}\n";
        assert_eq!(
            selected_in(source, &["C"], "T", "Q"),
            Some(vec!["B".to_string(), "Q".to_string()])
        );
    }
}
