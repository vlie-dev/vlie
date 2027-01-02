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
//!   from `FunctionLoc` alone (same structural derivation as `enclosing_type_ids`
//!   in `resolve`).
//!
//! - **Extension function receiver** — `fun Foo.bar() { … }` has `this: Foo`
//!   as an extension receiver. The receiver `TypeRef` lives in `FunctionItem`.
//!   Simple named types can be resolved via `file_import_map` and
//!   `workspace_type_index`.
//!
//!   A receiver type that is a type parameter stands for its bounds.
//!
//! The receiver of a function literal (`with(obj) { … }`) is the type
//! inference gives it, so `vlie-inference-bodies` searches those receivers itself.
//!
//! ## DSL marker restriction
//!
//! An annotation class annotated with `@kotlin.DslMarker` is a DSL marker. A
//! receiver whose type carries one, itself or through a supertype, hides
//! every receiver further out that carries the same one. Those are reached
//! only through an explicit `this@label` (REQ-2526).

mod class_scope;
mod type_var_bounds;

use std::collections::VecDeque;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use smallvec::SmallVec;
use vlie_declaration_index::{ClassViewKey, TypeScope};
use vlie_declarations_kotlin::{ClassifierLookup, ClassifierScope};
use vlie_hir_queries::{
    BodyWithSourceMap, FunctionLoc, ImplicitReceiver, ImplicitReceiverKind, ScopeIdx,
};
use vlie_item_tree::{MemberItem, Modifiers, Name, TypeRef};
use vlie_salsa::{Db, DeclOrigin, TypeId};

use crate::import_map::FileImportMap;
use crate::type_imports::{TypeImports, kotlin_class_named};

pub(crate) use class_scope::{
    JavaName, JavaScope, TypeVar, java_class_named, java_class_scope_name, java_member_types,
    unaugmented_java_scope_head,
};
pub use class_scope::{
    class_inherits_member_type, class_on_path, enclosing_member_type_is_ambiguous,
    resolve_supertype_ref, resolve_supertype_ref_in, resolve_type_ref_in_class,
    resolve_type_ref_in_class_in, resolve_type_ref_to_id_in_class_scope,
};
pub use type_var_bounds::{
    MemberUse, bound_offers_member, type_var_member_type, type_var_offers_member,
};

/// Static receivers in lexical order. The extension function introduces a
/// receiver inside the dispatch receiver's class scope (REQ-2524).
///
/// They are the function scope's. The receiver of a function literal inside
/// it is the type inference gives it, which `vlie-inference-bodies` searches first.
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
/// force is hidden and left out (it is reachable only as `this@label`). The
/// extension receivers are the bounds of one type parameter, so they are one
/// receiver, and a marker two of them share hides neither.
/// Whether one is hidden depends on the receivers before it alone, never on
/// the name sought, so the walk is the same for every name. Each receiver's
/// markers are read only when the walk reaches it, so a caller that stops
/// at the first receiver declaring its name reads no others.
pub fn receivers_in_force<'a, 'db>(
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
            if receiver.kind != ImplicitReceiverKind::Extension
                && markers.iter().any(|m| seen_markers.contains(m))
            {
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
    let tree = vlie_item_tree::queries::item_tree(db, source_file);

    vlie_declaration_index::navigate_class_item(tree, loc)?;

    // Static methods have no implicit dispatch receiver; a default
    // constructor and an annotation body are no member, so the class's own
    // receiver stands.
    if let Some(index) = func.member(db)
        && let Some(member) = vlie_declaration_index::class_member(tree, loc, index)
        && member_modifiers(member).contains(Modifiers::STATIC)
    {
        return None;
    }

    let fqn = vlie_declaration_index::compute_fqn(file, tree, loc);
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
/// type names no class.
fn compute_extension_receivers<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
) -> SmallVec<[ImplicitReceiver<'db>; 1]> {
    let Some(source_file) = db.lookup_file(func.file(db)) else {
        return SmallVec::new();
    };
    let tree = vlie_item_tree::queries::item_tree(db, source_file);
    // The body of a class that a body declares is still inside that body.
    let item_loc = func.item_loc(db).cloned();
    let declared = FunctionLoc::new(db, func.file(db), item_loc, func.owner(db), None);
    let (receiver, own) = match declared.property_item(db, tree) {
        Some(property) => (&property.receiver_type, &property.type_params),
        None => match declared.function_item(db, tree) {
            Some(function) => (&function.receiver_type, &function.type_params),
            None => return SmallVec::new(),
        },
    };
    let Some(receiver) = receiver else {
        return SmallVec::new();
    };
    let own: Vec<_> = own
        .iter()
        .map(|param| (param.name.clone(), param.bounds.clone()))
        .collect();
    let enclosing = crate::enclosing_type_ids(db, func);
    let mut classes = ReceiverClasses {
        db,
        imports: TypeImports::Map(file_import_map),
        enclosing: &enclosing,
        visited: Vec::new(),
        found: SmallVec::new(),
    };
    let written = TypeScope::in_classes(db, func.file(db), &enclosing);
    classes.add(receiver, &own, written);
    classes
        .found
        .into_iter()
        .map(|type_id| ImplicitReceiver {
            type_id,
            label: None,
            kind: ImplicitReceiverKind::Extension,
        })
        .collect()
}

/// The classes whose members the receiver type of an extension has.
struct ReceiverClasses<'a, 'db> {
    db: &'db dyn Db,
    imports: TypeImports<'a, 'db>,
    /// The classes around the extension, innermost first.
    enclosing: &'a [TypeId<'db>],
    /// The type parameters already read, each with its class, `None` for one
    /// of the extension itself, as parameters can bound each other.
    visited: Vec<(Option<TypeId<'db>>, Name)>,
    found: SmallVec<[TypeId<'db>; 1]>,
}

impl<'a, 'db> ReceiverClasses<'a, 'db> {
    /// Add the classes `receiver`, a type written in `written` beside the type
    /// parameters `own`, has the members of: its own, or those of its bounds
    /// when it names a type parameter.
    fn add(
        &mut self,
        receiver: &TypeRef,
        own: &[(Name, Box<[TypeRef]>)],
        written: TypeScope<'a, 'db>,
    ) {
        let mut receiver = receiver;
        while let TypeRef::Annotated { inner, .. } | TypeRef::DefinitelyNonNull(inner) = receiver {
            receiver = inner;
        }
        if let TypeRef::Named {
            qualifier, name, ..
        } = receiver
            && qualifier.is_empty()
        {
            if let Some((_, bounds)) = own.iter().find(|(param, _)| param == name) {
                if self.visit(written.header, name) {
                    for bound in bounds {
                        self.add(bound, own, written);
                    }
                }
                return;
            }
            let scope = ClassifierScope {
                file: written.file,
                enclosing: written.enclosing,
                type_params: &[],
                header: written.header,
                type_parameters: written.type_parameters,
            };
            if let ClassifierLookup::EnclosingTypeParam { owner, .. } =
                vlie_declarations_kotlin::resolve_kotlin_classifier(self.db, scope, &[], name)
            {
                self.add_class_parameter(owner, name);
                return;
            }
        }
        if let Some(class) = kotlin_class_named(self.db, self.imports, written, receiver)
            && !self.found.contains(&class)
        {
            self.found.push(class);
        }
    }

    /// Add the classes of the bounds of `name`, a type parameter of `owner`.
    /// They are written in the header of `owner`, outside its own classifiers.
    fn add_class_parameter(&mut self, owner: TypeId<'db>, name: &Name) {
        let params: Vec<_> =
            vlie_hir_queries::class_type_params(self.db, self.imports.view(self.db), owner)
                .iter()
                .map(|param| (param.name.clone(), param.bounds.clone()))
                .collect();
        let inside = self
            .enclosing
            .iter()
            .take_while(|&&class| class != owner)
            .count();
        let around = self.enclosing.get(inside + 1..).unwrap_or_default();
        let header = TypeScope::for_header(self.db, self.imports.file(), owner, around, &[]);
        let named = TypeRef::named([], name.clone());
        self.add(&named, &params, header);
    }

    /// Whether the bounds of this type parameter are still to read.
    fn visit(&mut self, owner: Option<TypeId<'db>>, name: &Name) -> bool {
        let key = (owner, name.clone());
        let is_new = !self.visited.contains(&key);
        if is_new {
            self.visited.push(key);
        }
        is_new
    }
}

/// The DSL markers of `type_id`: the annotation classes on it or on one of
/// its supertypes that are themselves annotated with `@kotlin.DslMarker`.
/// Two receivers clash when they share one.
///
/// An annotation on a source declaration resolves in its enclosing class
/// scope. A bytecode declaration's annotation resolves directly by FQN in
/// `from`'s view without consulting `from`'s import map. An annotation class
/// nothing declares is no marker.
#[salsa::tracked(returns(clone))]
pub fn dsl_markers_of<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::SourceFile,
    type_id: TypeId<'db>,
) -> Arc<[TypeId<'db>]> {
    let view = ClassViewKey::of_file(db, from.file_id(db));
    let mut markers = Vec::new();
    let mut visited = FxHashSet::from_iter([type_id]);
    let mut queue = VecDeque::from([type_id]);
    while let Some(class) = queue.pop_front() {
        let decl = vlie_declaration_index::type_decl_in(db, view, class);
        // A class that a body declares is in no index.
        let annotations = vlie_hir_queries::local_class_item(db, class)
            .map_or_else(|| decl.annotations(db), |item| item.annotations.into());
        if !annotations.is_empty() {
            for annotation in annotations.iter() {
                if let Some(marker) = annotation_class(db, view, class, annotation)
                    && !markers.contains(&marker)
                    && is_dsl_marker(db, view, marker)
                {
                    markers.push(marker);
                }
            }
        } else if matches!(class.origin(db), DeclOrigin::Bytecode) {
            for dotted in decl.class_file_annotations(db) {
                let annotation = bytecode_annotation_from_dotted(dotted);
                if let Some(marker) = resolve_bytecode_annotation_fqn(db, view, &annotation)
                    && !markers.contains(&marker)
                    && is_dsl_marker(db, view, marker)
                {
                    markers.push(marker);
                }
            }
        }
        for supertype in crate::direct_supertypes_in(db, view, class).iter() {
            if visited.insert(supertype) {
                queue.push_back(supertype);
            }
        }
    }
    markers.into()
}

/// Whether the annotation class `annotation` is itself annotated with
/// `@kotlin.DslMarker`, whatever name its file writes for that.
fn is_dsl_marker<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, annotation: TypeId<'db>) -> bool {
    let decl = vlie_declaration_index::type_decl_in(db, view, annotation);
    let matches_dsl_marker = |meta: &vlie_item_tree::Annotation, resolved: Option<TypeId<'db>>| {
        match resolved {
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
        }
    };
    let annotations = decl.annotations(db);
    if !annotations.is_empty() {
        return annotations
            .iter()
            .any(|meta| matches_dsl_marker(meta, annotation_class(db, view, annotation, meta)));
    }
    if matches!(annotation.origin(db), DeclOrigin::Bytecode) {
        return decl.class_file_annotations(db).iter().any(|dotted| {
            let meta = bytecode_annotation_from_dotted(dotted);
            let resolved = resolve_bytecode_annotation_fqn(db, view, &meta);
            matches_dsl_marker(&meta, resolved)
        });
    }
    false
}

/// Build an [`vlie_item_tree::Annotation`] view of a dotted class-file annotation
/// name (such as `"p.HtmlDsl"` or `"p.Outer.HtmlDsl"`).
fn bytecode_annotation_from_dotted(dotted: &str) -> vlie_item_tree::Annotation {
    let (package, simple) = dotted.rsplit_once('.').unwrap_or(("", dotted));
    vlie_item_tree::Annotation {
        name: Name::new(simple),
        qualifier: (!package.is_empty()).then(|| package.split('.').map(Name::new).collect()),
        use_site: None,
        arguments: Box::default(),
    }
}

/// The class `annotation`, attached to `annotated_class`, names in `view`.
fn annotation_class<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    annotated_class: TypeId<'db>,
    annotation: &vlie_item_tree::Annotation,
) -> Option<TypeId<'db>> {
    let written = || {
        let qualifier = annotation.qualifier.clone().unwrap_or_default();
        TypeRef::named(qualifier, annotation.name.clone())
    };
    if matches!(annotated_class.origin(db), DeclOrigin::Local { .. }) {
        return crate::hierarchy::body_resolve_type_ref(db, annotated_class, &written())
            .map(|id| vlie_declaration_index::canonical_in_view(db, view, id));
    }
    if let Some(scope) = declaring_file(db, annotated_class) {
        let fqn = annotated_class.fqn(db);
        let enclosing = &fqn.class_path[..fqn.class_path.len().saturating_sub(1)];
        return resolve_type_ref_to_id_in_class_scope(
            db,
            &crate::file_import_map(db, scope),
            &written(),
            enclosing,
        )
        .map(|id| vlie_declaration_index::canonical_in_view(db, view, id));
    }
    resolve_bytecode_annotation_fqn(db, view, annotation)
}

/// Resolve a bytecode annotation directly by its qualified name in `view`
/// without consulting any caller's `FileImportMap`.
///
/// Step 1 resolves the exact unsplit `qualifier` + `[annotation.name]` so
/// literal `$` identifiers (`p.My$Marker`, `p.$Dsl`, `p$1.Marker`) and dotted
/// nested annotations stay intact. Step 2 runs only when Step 1 misses and
/// `annotation.name` contains `$`, keeping the package qualifier unsplit and
/// splitting `annotation.name` across `$` boundaries where a class of the name
/// before one is declared, so `Outer$My$Marker` can be the member `My$Marker`
/// of `Outer`.
fn resolve_bytecode_annotation_fqn<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    annotation: &vlie_item_tree::Annotation,
) -> Option<TypeId<'db>> {
    let qualifier = annotation.qualifier.as_deref().unwrap_or(&[]);
    let mut raw: SmallVec<[&str; 6]> = SmallVec::with_capacity(qualifier.len() + 1);
    raw.extend(qualifier.iter().map(Name::as_str));
    raw.push(annotation.name.as_str());
    let name = annotation.name.as_str();
    let exact = resolve_annotation_segments(db, view, &raw);
    if let Some(found) = exact {
        // A bytecode nested class such as `p.Outer$HtmlDsl` is indexed both
        // under its raw binary name and as a member of `p.Outer`. Prefer the
        // canonical nested identity when an enclosing class declares it, while
        // keeping literal-`$` top-level classes (`p.My$Dsl`, `p.$Dsl`) intact.
        if matches!(found.origin(db), DeclOrigin::Bytecode)
            && name.contains('$')
            && let Some(nested) = resolve_dollar_nested_annotation(db, view, qualifier, name)
        {
            return Some(nested);
        }
        return Some(found);
    }

    if !name.contains('$') {
        return None;
    }
    resolve_dollar_nested_annotation(db, view, qualifier, name)
}

fn resolve_dollar_nested_annotation<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    qualifier: &[Name],
    name: &str,
) -> Option<TypeId<'db>> {
    if !qualifier.is_empty() {
        let qual_segs: SmallVec<[&str; 4]> = qualifier.iter().map(Name::as_str).collect();
        if let Some(outer) = resolve_annotation_segments(db, view, &qual_segs)
            && let Some(found) = resolve_nested_dollar_chain(db, view, outer, name)
        {
            return Some(found);
        }
    }
    let package = qualifier
        .iter()
        .map(Name::as_str)
        .collect::<Vec<_>>()
        .join(".");
    // The shortest class first: a member class is in the index by its binary
    // name as well, and its canonical identity is the one its top-level class
    // leads to.
    for (idx, _) in name.match_indices('$') {
        let top = &name[..idx];
        let tail = &name[idx + 1..];
        if top.is_empty() || tail.is_empty() {
            continue;
        }
        if let Some(outer) =
            vlie_declaration_index::resolve_type_id_in_view(db, view, &package, top)
            && let Some(found) = resolve_nested_dollar_chain(db, view, outer, tail)
        {
            return Some(found);
        }
    }
    None
}

fn resolve_annotation_segments<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    segments: &[&str],
) -> Option<TypeId<'db>> {
    for split in (0..segments.len()).rev() {
        let package = segments[..split].join(".");
        let top = segments[split];
        if let Some(outer) =
            vlie_declaration_index::resolve_type_id_in_view(db, view, &package, top)
            && let Some(found) = segments[split + 1..].iter().try_fold(outer, |owner, &seg| {
                vlie_declaration_index::declared_nested_type_id_in(db, view, owner, seg)
            })
        {
            return Some(found);
        }
    }
    None
}

/// The class the `$`-separated binary name `remainder` names inside `owner`.
/// The member class with the shortest name comes first, as the index has the
/// class file of `Outer.In.Deep` under `Outer` by the name `In$Deep` too. A
/// dollar sign that starts or ends a name separates nothing.
fn resolve_nested_dollar_chain<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    remainder: &str,
) -> Option<TypeId<'db>> {
    let member =
        |name: &str| vlie_declaration_index::declared_nested_type_id_in(db, view, owner, name);
    remainder
        .match_indices('$')
        .filter(|&(at, _)| at > 0 && at + 1 < remainder.len())
        .find_map(|(at, _)| {
            let child = member(&remainder[..at])?;
            resolve_nested_dollar_chain(db, view, child, &remainder[at + 1..])
        })
        .or_else(|| member(remainder))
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
