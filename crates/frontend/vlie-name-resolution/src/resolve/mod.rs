// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Simple-name and qualified-path resolution entry points.
//!
//! Implements the scope-tower simple-name lookup and segment-by-segment
//! qualified path resolution described in
//! `project/specs/SPC-0600-name-resolution.md`. Resolution collects all
//! scope-visible candidates and leaves overload selection, applicability
//! filtering, and expression-receiver typing to `vlie-inference-bodies`.

use smallvec::{SmallVec, smallvec};
use smol_str::SmolStr;
use vlie_hir_queries::{BodyWithSourceMap, FunctionLoc, Path, ScopeIdx};
use vlie_item_tree::{Name, PackageName};
use vlie_salsa::{Db, DeclOrigin, FileId, Language, TypeId};

use crate::import_map::FileImportMap;
use crate::types::{ImportTarget, Namespace, PathResolution, ResolvedName, StarImportSource};

pub mod enclosing;
mod facts;
mod file_imports;
pub mod kotlin_scopes;
mod lookup;
pub mod member_closure;
pub mod member_shape;
pub mod shared;
pub mod visibility;

#[cfg(test)]
mod tests;

// ── Re-exports ──────────────────────────────────────────────────────────────

pub use enclosing::{
    CaptureSite, CapturedLocal, capture_scope, capture_site, captured_local, class_layers,
    enclosing_type_ids,
};
pub use facts::{ResolutionFacts, SwitchFacts, WrittenFacts};
pub use file_imports::{java_file_scope, resolve_callable_type_name};
pub use kotlin_scopes::{package_callable_class, package_class};
pub use member_closure::{
    is_inherited, is_inherited_by, members_over_type_closure, members_over_type_closure_any,
};
pub(crate) use member_closure::{members_over_type_closure_impl, members_over_type_closure_keyed};
pub(crate) use member_shape::ParamKeys;
pub use shared::{is_visible, without_functions};
pub use visibility::visible_by_origin;
pub(crate) use visibility::{
    is_java_static_importable, is_static_imported_member, java_import_reaches,
};

use enclosing::members_of_enclosing;
use file_imports::{ImportLookup, resolve_name_via_import_map};
use visibility::{import_target_to_resolved, is_resolved_name_visible, type_is_visible};

/// Size all resolution query memos (`member_closure`, `body_uses`,
/// `scope_answers`, and `visible_names_in_scope`) for `budget`.
pub(crate) fn set_memo_capacity(db: &mut dyn Db, budget: vlie_core::MemoBudget) {
    member_closure::set_memo_capacity(db, budget);
    lookup::set_memo_capacity(db, budget);
}

// ── resolve_name_in_body ─────────────────────────────────────────────────────

/// Resolve a single (unqualified) name visible at `scope` inside `func`.
///
/// Walks the resolution priority tower, returning as soon as a step yields at
/// least one namespace-matching candidate:
///
/// 1. Local bindings and parameters in `body.scopes` — innermost first, with
///    JLS 6.3.2 conditional pattern scopes evaluated via `facts`.
/// 2. Local and anonymous class layers and captured locals (in Kotlin,
///    captured locals of enclosing bodies rank ahead of class layers).
/// 3. Kotlin implicit receivers (extension receiver, then dispatch receiver,
///    honoring `@DslMarker` hiding).
/// 4. Enclosing class members and nested types (plus Kotlin companions and
///    nested typealiases), innermost first.
/// 5. Explicit file imports.
/// 6. Same-package declarations (plus Kotlin file-local top-levels and
///    default named imports).
/// 7. On-demand star imports, implicit language imports, and Java module
///    imports (`module_on_demand`).
///
/// Returns an empty `SmallVec` when nothing matches — never panics and never
/// returns [`ResolvedName::Error`].
///
/// `body` must be the exact [`BodyWithSourceMap`] whose scope arena minted
/// `scope` (REQ-9107). `facts` supplies whether a Java `switch` statement is
/// enhanced by its selector's inferred type (see [`ResolutionFacts`]).
#[expect(
    clippy::too_many_arguments,
    reason = "parameters not yet grouped; #865"
)]
pub fn resolve_name_in_body<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    ns: Namespace,
    facts: &dyn ResolutionFacts<'db>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    lookup::Lookup {
        db,
        func,
        body,
        scope,
        imports: file_import_map,
        mode: lookup::Mode::Visible(ns),
        accepts: None,
        default_imports: true,
    }
    .resolve(name, facts)
}

/// Like [`resolve_name_in_body`], for a Kotlin callable reference (`::name`),
/// using [`vlie_declaration_index::KotlinApiUseSite::Reference`] so `@get:SinceKotlin` and
/// `@set:SinceKotlin` do not hide the reference.
#[expect(
    clippy::too_many_arguments,
    reason = "parameters not yet grouped; #865"
)]
pub fn resolve_reference_name_in_body<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    ns: Namespace,
    facts: &dyn ResolutionFacts<'db>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    lookup::Lookup {
        db,
        func,
        body,
        scope,
        imports: file_import_map,
        mode: lookup::Mode::Reference(ns),
        accepts: None,
        default_imports: true,
    }
    .resolve(name, facts)
}

/// Resolve a Kotlin name read with no call, `name` or `name.member`. Only
/// what has a value answers: a function of the name, local, member or
/// top-level, is no candidate and hides no property further out (Kotlin
/// specification, "Overload resolution": a property-like reference takes
/// properties and objects). Classifiers are the caller's to look up, and so
/// is a name only a function answers, through [`resolve_name_in_body`].
pub fn resolve_kotlin_variable_in_body<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    facts: &dyn ResolutionFacts<'db>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    resolve_kotlin_variable_in_body_for_use(
        db,
        file_import_map,
        func,
        body,
        scope,
        name,
        false,
        facts,
    )
}

/// Like [`resolve_kotlin_variable_in_body`], specifying whether the bare name
/// is the target of a plain assignment write (`write = true`, observing setter
/// rather than getter `@SinceKotlin` bounds).
#[expect(
    clippy::too_many_arguments,
    reason = "parameters not yet grouped; #865"
)]
pub fn resolve_kotlin_variable_in_body_for_use<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    write: bool,
    facts: &dyn ResolutionFacts<'db>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    lookup::Lookup {
        db,
        func,
        body,
        scope,
        imports: file_import_map,
        mode: lookup::Mode::KotlinVariable {
            access: true,
            write,
        },
        accepts: None,
        default_imports: true,
    }
    .resolve(name, facts)
}

/// Resolve a Kotlin value read with a use-site predicate at each level.
/// The predicate selects readable declarations, including any method that
/// represents a property, and enforces use-site visibility.
pub fn resolve_matching_kotlin_variable_in_body<'db>(
    db: &'db dyn Db,
    site: &UseSite<'_, 'db>,
    name: &str,
    facts: &dyn ResolutionFacts<'db>,
    accepts: &dyn Fn(&ResolvedName<'db>) -> bool,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    lookup::Lookup {
        db,
        func: site.func,
        body: site.body,
        scope: site.scope,
        imports: site.imports,
        mode: lookup::Mode::KotlinVariable {
            access: true,
            write: false,
        },
        accepts: Some(accepts),
        default_imports: true,
    }
    .resolve(name, facts)
}

/// Like [`resolve_kotlin_variable_in_body`], without filtering by visibility,
/// so a caller can distinguish an inaccessible property from a missing one.
pub fn resolve_kotlin_variable_in_body_any<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    facts: &dyn ResolutionFacts<'db>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    resolve_kotlin_variable_in_body_any_for_use(
        db,
        file_import_map,
        func,
        body,
        scope,
        name,
        false,
        facts,
    )
}

/// Like [`resolve_kotlin_variable_in_body_any`], specifying whether the bare
/// name is the target of a plain assignment write.
#[expect(
    clippy::too_many_arguments,
    reason = "parameters not yet grouped; #865"
)]
pub fn resolve_kotlin_variable_in_body_any_for_use<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    write: bool,
    facts: &dyn ResolutionFacts<'db>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    lookup::Lookup {
        db,
        func,
        body,
        scope,
        imports: file_import_map,
        mode: lookup::Mode::KotlinVariable {
            access: false,
            write,
        },
        accepts: None,
        default_imports: true,
    }
    .resolve(name, facts)
}

/// Resolve the callee of an invocation (`f(...)`).
///
/// In Java (JLS 6.5.7.1), searches the method namespace so fields and locals
/// do not shadow callable methods, falling back to the value namespace when
/// nothing callable is in scope. In Kotlin, delegates to
/// [`resolve_name_in_body`] in [`Namespace::Value`].
pub fn resolve_callee_in_body<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    facts: &dyn ResolutionFacts<'db>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let is_java = db
        .lookup_file(func.file(db))
        .is_some_and(|sf| sf.language(db) == Language::Java);
    if !is_java {
        return resolve_name_in_body(
            db,
            file_import_map,
            func,
            body,
            scope,
            name,
            Namespace::Value,
            facts,
        );
    }
    let callable = lookup::Lookup {
        db,
        func,
        body,
        scope,
        imports: file_import_map,
        mode: lookup::Mode::JavaCallee,
        accepts: None,
        default_imports: true,
    }
    .resolve(name, facts);
    if !callable.is_empty() {
        return callable;
    }
    resolve_name_in_body(
        db,
        file_import_map,
        func,
        body,
        scope,
        name,
        Namespace::Value,
        facts,
    )
}

/// Where a body uses a name: the body `func` addresses, the scope of the use
/// in it, and the imports of its file.
pub struct UseSite<'a, 'db> {
    /// The file's import map.
    pub imports: &'a FileImportMap<'db>,
    /// The function or initializer body address.
    pub func: FunctionLoc<'db>,
    /// The lowered body whose scope arena minted `scope`.
    pub body: &'a BodyWithSourceMap<'db>,
    /// The lexical scope of the use.
    pub scope: ScopeIdx<'db>,
}

/// Resolve the callee of a Kotlin call through a receiver (`receiver.f(...)`)
/// that no member of the receiver answers: the extensions named `name` in the
/// nearest scope that has one `accepts` takes for the receiver.
pub fn resolve_extension_in_body<'db>(
    db: &'db dyn Db,
    site: &UseSite<'_, 'db>,
    name: &str,
    facts: &dyn ResolutionFacts<'db>,
    accepts: &dyn Fn(&ResolvedName<'db>) -> bool,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    resolve_matching_value_in_body(db, site, name, facts, accepts)
}

/// Resolve the nearest scope with a value-namespace declaration accepted by
/// `accepts`. Rejected names do not end the scope walk.
pub fn resolve_matching_value_in_body<'db>(
    db: &'db dyn Db,
    site: &UseSite<'_, 'db>,
    name: &str,
    facts: &dyn ResolutionFacts<'db>,
    accepts: &dyn Fn(&ResolvedName<'db>) -> bool,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    lookup::Lookup {
        db,
        func: site.func,
        body: site.body,
        scope: site.scope,
        imports: site.imports,
        mode: lookup::Mode::Visible(Namespace::Value),
        accepts: Some(accepts),
        default_imports: true,
    }
    .resolve(name, facts)
}

/// A Kotlin lexical level, with the written block preferred where the scope
/// tree represents a block as several declaration segments.
#[derive(Copy, Clone, PartialEq, Eq)]
enum KotlinCallLevel<'db> {
    Block(rowan::TextRange),
    Scope(ScopeIdx<'db>),
}

/// Resolve a Kotlin call through declarations and, in both namespaces,
/// classifiers in the first scope whose candidate `accepts` accepts.
pub fn resolve_kotlin_call_in_body<'db>(
    db: &'db dyn Db,
    site: &UseSite<'_, 'db>,
    name: &str,
    at: Option<rowan::TextSize>,
    ns: Namespace,
    facts: &dyn ResolutionFacts<'db>,
    accepts: &dyn Fn(&ResolvedName<'db>) -> bool,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let locals = kotlin_call_locals(db, site, name, at, ns, false, accepts);
    if !locals.is_empty() {
        return locals;
    }
    lookup::Lookup {
        db,
        func: site.func,
        body: site.body,
        scope: site.scope,
        imports: site.imports,
        mode: lookup::Mode::KotlinCallee(ns),
        accepts: Some(accepts),
        default_imports: true,
    }
    .resolve_at(name, at, facts)
}

/// Classes with the written `name` inherited by Kotlin object literals whose
/// superclass argument lists contain `at`, innermost first. These scopes
/// supply classifiers without introducing an implicit instance receiver.
pub fn kotlin_supertype_argument_classifiers<'db>(
    db: &'db dyn Db,
    imports: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    body: &vlie_hir_queries::Body<'db>,
    name: &str,
    at: rowan::TextSize,
) -> SmallVec<[(rowan::TextRange, TypeId<'db>); 1]> {
    if !imports.language.is_kotlin()
        || body.anonymous_classes.is_empty()
        || !std::ptr::eq(body, &vlie_hir_queries::function_body(db, func).body)
    {
        return SmallVec::new();
    }
    let sites = vlie_hir_queries::body_sites(db, func);
    let mut result: SmallVec<[(rowan::TextRange, TypeId<'db>); 1]> = SmallVec::new();
    for (index, range) in sites
        .kotlin()
        .anonymous_supertype_arguments_in_body()
        .iter()
        .enumerate()
    {
        let Some(range) = range.filter(|range| range.contains(at)) else {
            continue;
        };
        let Ok(index) = u32::try_from(index) else {
            continue;
        };
        let owner = vlie_hir_queries::anonymous_class_type_id(db, func, index);
        let mut enclosing = vec![owner];
        enclosing.extend(crate::hierarchy::body_scopes(db, func, owner));
        let scope = vlie_declarations_kotlin::ClassifierScope {
            file: imports.file,
            enclosing: &enclosing,
            type_params: &[],
            header: None,
            type_parameters: vlie_declaration_index::TypeParameterScope::for_file(db, imports.file),
        };
        let class = match vlie_declarations_kotlin::lookup_kotlin_inherited_classifier(
            db, scope, owner, name,
        ) {
            Some(vlie_declarations_kotlin::ClassifierLookup::Class { type_id, .. }) => {
                Some(type_id)
            }
            Some(vlie_declarations_kotlin::ClassifierLookup::Alias(alias)) => {
                crate::type_imports::resolved_alias_loc_class(
                    db,
                    crate::type_imports::TypeImports::Map(imports),
                    alias,
                    &[],
                    0,
                    &|_, _| None,
                )
            }
            _ => None,
        };
        if let Some(class) = class {
            result.push((range, class));
        }
    }
    result.sort_by_key(|(range, _)| range.len());
    result
}

/// The first applicable lexical block of a Kotlin call, including constructors.
/// Captured bindings retain the identity of the declaring body.
pub(super) fn kotlin_call_locals<'db>(
    db: &'db dyn Db,
    site: &UseSite<'_, 'db>,
    name: &str,
    at: Option<rowan::TextSize>,
    ns: Namespace,
    captured: bool,
    accepts: &dyn Fn(&ResolvedName<'db>) -> bool,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let scopes = &site.body.scopes;
    let bindings: Vec<_> = scopes.bindings_named(site.scope, name).collect();
    // Site ranges are indexed by the tracked body's binding and class IDs.
    let sites = ((!bindings.is_empty()
        || ns == Namespace::Both && !site.body.body.local_classes.is_empty())
        && std::ptr::eq(
            site.body,
            vlie_hir_queries::function_body(db, site.func).as_ref(),
        ))
    .then(|| vlie_hir_queries::body_sites(db, site.func));
    let mut declarations: Vec<_> = bindings
        .into_iter()
        .filter_map(|(declaring, binding)| {
            let lexical_scope = scopes.block_scope(declaring)?;
            let level = sites
                .as_ref()
                .and_then(|sites| sites.kotlin().local_declaration_block_in_body(binding))
                .map_or(
                    KotlinCallLevel::Scope(lexical_scope),
                    KotlinCallLevel::Block,
                );
            Some((
                lexical_scope,
                level,
                if captured {
                    ResolvedName::Captured {
                        owner: site.func,
                        binding,
                    }
                } else {
                    ResolvedName::Local(binding)
                },
            ))
        })
        .collect();
    for (index, class) in site
        .body
        .body
        .local_classes
        .iter()
        .enumerate()
        .filter(|_| ns == Namespace::Both)
    {
        if class.name != name
            || class.parent_local_index.is_some()
            || class.parent_anonymous_index.is_some()
        {
            continue;
        }
        let local_site = sites
            .as_ref()
            .and_then(|sites| sites.local_class_scope_in_body(index));
        if let Some(at) = at
            && !local_site.is_some_and(|scope| {
                scope.block_in_body().contains(at) && scope.declared_in_body().start() <= at
            })
        {
            continue;
        }
        let Some(block) = scopes
            .local_class_scopes
            .get(index)
            .and_then(|&scope| scopes.block_scope(scope))
        else {
            continue;
        };
        if block != site.scope && !scopes.strictly_encloses(block, site.scope) {
            continue;
        }
        let Ok(index) = u32::try_from(index) else {
            continue;
        };
        if let Some(class) =
            vlie_hir_queries::local_class_type_id(db, &site.body.body, site.func, index)
        {
            let level = local_site.map_or(KotlinCallLevel::Scope(block), |scope| {
                KotlinCallLevel::Block(scope.block_in_body())
            });
            declarations.push((block, level, ResolvedName::Type(class)));
        }
    }
    declarations.sort_by(|(a_scope, a, _), (b_scope, b, _)| {
        use std::cmp::Ordering;
        match (a, b) {
            (KotlinCallLevel::Block(a), KotlinCallLevel::Block(b)) => a.len().cmp(&b.len()),
            _ if scopes.strictly_encloses(*a_scope, *b_scope) => Ordering::Greater,
            _ if scopes.strictly_encloses(*b_scope, *a_scope) => Ordering::Less,
            (KotlinCallLevel::Block(_), KotlinCallLevel::Scope(_)) => Ordering::Less,
            (KotlinCallLevel::Scope(_), KotlinCallLevel::Block(_)) => Ordering::Greater,
            _ => Ordering::Equal,
        }
    });
    let mut level = None;
    let mut locals = SmallVec::new();
    for (_, block, candidate) in declarations {
        if Some(block) != level {
            if !locals.is_empty() {
                return locals;
            }
            level = Some(block);
        }
        if accepts(&candidate) {
            locals.push(candidate);
        }
    }
    locals
}

/// Resolve `name` to the extension functions `accepts` takes in the scopes
/// written or declared by the file (omitting Kotlin default imports).
pub fn resolve_extension_in_written_scopes<'db>(
    db: &'db dyn Db,
    site: &UseSite<'_, 'db>,
    name: &str,
    facts: &dyn ResolutionFacts<'db>,
    accepts: &dyn Fn(&ResolvedName<'db>) -> bool,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    lookup::Lookup {
        db,
        func: site.func,
        body: site.body,
        scope: site.scope,
        imports: site.imports,
        mode: lookup::Mode::Visible(Namespace::Value),
        accepts: Some(accepts),
        default_imports: false,
    }
    .resolve(name, facts)
}

/// Resolve `name` to the extension properties `accepts` takes in the scopes
/// [`resolve_extension_in_written_scopes`] searches for functions, those the
/// Kotlin API version has for `use_site`.
pub fn resolve_extension_property_in_written_scopes<'db>(
    db: &'db dyn Db,
    site: &UseSite<'_, 'db>,
    name: &str,
    use_site: vlie_declaration_index::KotlinApiUseSite,
    facts: &dyn ResolutionFacts<'db>,
    accepts: &dyn Fn(&ResolvedName<'db>) -> bool,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    lookup::Lookup {
        db,
        func: site.func,
        body: site.body,
        scope: site.scope,
        imports: site.imports,
        mode: lookup::Mode::ExtensionProperty(use_site),
        accepts: Some(accepts),
        default_imports: false,
    }
    .resolve(name, facts)
}

/// Resolve `name` to the extension functions `accepts` takes at `scope`, as
/// [`resolve_extension_in_body`] does but whatever their visibility from
/// here: a use of one its visibility hides still resolves to it, and the
/// use reports the access (SPC-0600).
pub fn resolve_extension_in_body_any<'db>(
    db: &'db dyn Db,
    site: &UseSite<'_, 'db>,
    name: &str,
    facts: &dyn ResolutionFacts<'db>,
    accepts: &dyn Fn(&ResolvedName<'db>) -> bool,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    lookup::Lookup {
        db,
        func: site.func,
        body: site.body,
        scope: site.scope,
        imports: site.imports,
        mode: lookup::Mode::Any(Namespace::Value),
        accepts: Some(accepts),
        default_imports: true,
    }
    .resolve(name, facts)
}

/// Whether member `member_index` of `owner` is available to `from_file` at
/// `use_site` under the compilation's effective Kotlin API version.
///
/// Always returns `true` for non-Kotlin readers.
pub fn is_kotlin_member_available<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    member_index: u32,
    from_file: FileId,
    use_site: vlie_declaration_index::KotlinApiUseSite,
) -> bool {
    let Some(sf) = db.lookup_file(from_file) else {
        return true;
    };
    if !sf.language(db).is_kotlin() {
        return true;
    }
    let api = vlie_salsa::kotlin_api_version(db, from_file);
    if let DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. } = owner.origin(db)
        && let Some(members) = vlie_hir_queries::local_or_anon_members(db, owner)
    {
        return members
            .get(member_index as usize)
            .is_none_or(|member| local_member_available_at(db, file, member, api, use_site));
    }
    vlie_declaration_index::type_decl_from(db, from_file, owner)
        .member_kotlin_api_availability(db, member_index)
        .available_at(api, use_site)
}

/// Whether `candidate` is available at the Kotlin API version effective for
/// `from_file` for `use_site`.
///
/// Always returns `true` for non-Kotlin readers and for non-callable
/// declarations (classifiers, locals, packages, errors). Callable declarations
/// annotated with `@SinceKotlin("V")` (without `@WasExperimental`) or carrying
/// a hidden `API_VERSION` requirement in bytecode metadata are hidden from
/// resolution when the bound applying to `use_site` exceeds the compilation's
/// effective API version.
pub fn is_kotlin_callable_available_at<'db>(
    db: &'db dyn Db,
    candidate: &ResolvedName<'db>,
    from_file: FileId,
    use_site: vlie_declaration_index::KotlinApiUseSite,
) -> bool {
    let Some(sf) = db.lookup_file(from_file) else {
        return true;
    };
    if !sf.language(db).is_kotlin() {
        return true;
    }
    let api = vlie_salsa::kotlin_api_version(db, from_file);
    match *candidate {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => is_kotlin_member_available(db, owner, member_index, from_file, use_site),
        ResolvedName::TopLevelFn { file, item_index } => {
            vlie_declaration_index::top_level_fn_api_availability(db, file, item_index)
                .available_at(api, use_site)
        }
        ResolvedName::ScriptProperty { file, item_index } => {
            vlie_declaration_index::script_property_api_availability(db, file, item_index)
                .available_at(api, use_site)
        }
        ResolvedName::Type(_)
        | ResolvedName::Local(_)
        | ResolvedName::Captured { .. }
        | ResolvedName::Package(_)
        | ResolvedName::Error => true,
    }
}

/// Whether `name` matches an unqualified Kotlin callable or typealias in scope
/// of `func` that was hidden by Kotlin API-version availability for a callable
/// reference ([`vlie_declaration_index::KotlinApiUseSite::Reference`]).
pub fn has_api_hidden_unqualified_reference<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    name: &str,
) -> bool {
    if !map.language.is_kotlin() {
        return false;
    }
    let from = func.file(db);
    let api = vlie_salsa::kotlin_api_version(db, from);
    let use_site = vlie_declaration_index::KotlinApiUseSite::Reference;
    let is_hidden_resolved = |resolved: &ResolvedName<'db>| {
        !is_kotlin_callable_available_at(db, resolved, from, use_site)
    };

    for owner in enclosing_type_ids(db, func) {
        if members_over_type_closure_impl(db, owner, name, from, true)
            .iter()
            .any(is_hidden_resolved)
        {
            return true;
        }
    }
    if let Some(targets) = map.explicit.get(name) {
        for target in targets {
            if let ImportTarget::TypeAlias(alias) = target
                && !vlie_declarations_kotlin::type_alias_api_availability(db, from, *alias)
                    .available_at(api, use_site)
            {
                return true;
            }
            if let Some(resolved) = import_target_to_resolved(db, from, target) {
                let resolved = kotlin_scopes::source_facade_member_as_name(db, resolved);
                if is_hidden_resolved(&resolved) {
                    return true;
                }
            }
        }
    }
    let mut own_hidden = false;
    kotlin_scopes::own_file_top_level_names(db, from, |declared, target| {
        if declared == name && is_hidden_resolved(&target) {
            own_hidden = true;
        }
    });
    if own_hidden {
        return true;
    }
    let from_pkg = shared::package_to_string(&map.package);
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    let check_pkg = |pkg: &str| {
        if let Some(alias) = vlie_declarations_kotlin::package_type_alias(db, from, pkg, name)
            && !vlie_declarations_kotlin::type_alias_api_availability(db, from, alias)
                .available_at(api, use_site)
        {
            return true;
        }
        if vlie_declaration_index::source_package_members(db, from, pkg, name)
            .into_iter()
            .map(|m| {
                if m.is_function {
                    ResolvedName::TopLevelFn {
                        file: m.file,
                        item_index: m.item_index,
                    }
                } else {
                    ResolvedName::Member {
                        owner: m.facade,
                        member_index: m.item_index,
                    }
                }
            })
            .any(|r| is_hidden_resolved(&r))
        {
            return true;
        }
        vlie_declaration_index::classpath_package_members(db, view, pkg, name)
            .map(|(owner, member_index)| ResolvedName::Member {
                owner,
                member_index,
            })
            .any(|r| is_hidden_resolved(&r))
    };
    if check_pkg(&from_pkg) {
        return true;
    }
    for star in &map.on_demand {
        match &star.source {
            StarImportSource::Package(pkg) => {
                if check_pkg(&shared::join_package(pkg)) {
                    return true;
                }
            }
            StarImportSource::Type(class) | StarImportSource::Static(class) => {
                if members_over_type_closure_impl(db, *class, name, from, true)
                    .iter()
                    .any(is_hidden_resolved)
                {
                    return true;
                }
                if let Some(alias) =
                    vlie_declarations_kotlin::declared_type_alias(db, view, *class, name)
                    && !vlie_declarations_kotlin::type_alias_api_availability(db, from, alias)
                        .available_at(api, use_site)
                {
                    return true;
                }
            }
        }
    }
    false
}

/// [`is_kotlin_callable_available_at`] for an ordinary read or call
/// ([`vlie_declaration_index::KotlinApiUseSite::Read`]).
pub fn is_kotlin_callable_available<'db>(
    db: &'db dyn Db,
    candidate: &ResolvedName<'db>,
    from_file: FileId,
) -> bool {
    is_kotlin_callable_available_at(
        db,
        candidate,
        from_file,
        vlie_declaration_index::KotlinApiUseSite::Read,
    )
}

/// Whether `member` of a local or anonymous class `file` declares is
/// available at `api` for `use_site`.
fn local_member_available_at(
    db: &dyn Db,
    file: FileId,
    member: &vlie_item_tree::MemberItem,
    api: vlie_core::KotlinVersion,
    use_site: vlie_declaration_index::KotlinApiUseSite,
) -> bool {
    match member {
        vlie_item_tree::MemberItem::Method(m) => {
            vlie_declaration_index::source_api_availability(db, file, &m.annotations)
                .available_at(api, use_site)
        }
        vlie_item_tree::MemberItem::Constructor(c) => {
            vlie_declaration_index::source_api_availability(db, file, &c.annotations)
                .available_at(api, use_site)
        }
        vlie_item_tree::MemberItem::Property(p) => {
            vlie_declaration_index::source_property_api_availability(
                db,
                file,
                &p.annotations,
                &p.accessors,
            )
            .available_at(api, use_site)
        }
        vlie_item_tree::MemberItem::EnumConstant(ec) => {
            vlie_declaration_index::source_api_availability(db, file, &ec.annotations)
                .available_at(api, use_site)
        }
        _ => true,
    }
}

/// The extension properties named `name` on one dispatch receiver that the
/// Kotlin API version has for `use_site`. Local and anonymous classes store
/// their declarations in the declaring body. The inference caller supplies
/// inferred supertypes of body classes.
pub fn extension_properties_of_dispatch_for_use<'db>(
    db: &'db dyn Db,
    from: FileId,
    dispatch: TypeId<'db>,
    name: &str,
    use_site: vlie_declaration_index::KotlinApiUseSite,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    if let Some(members) = vlie_hir_queries::local_or_anon_members(db, dispatch) {
        return members
            .iter()
            .enumerate()
            .filter_map(|(index, member)| {
                let vlie_item_tree::MemberItem::Property(property) = member else {
                    return None;
                };
                let member_index = u32::try_from(index).ok()?;
                if !is_kotlin_member_available(db, dispatch, member_index, from, use_site) {
                    return None;
                }
                (property.name.as_str() == name && property.receiver_type.is_some()).then_some(
                    ResolvedName::Member {
                        owner: dispatch,
                        member_index,
                    },
                )
            })
            .collect();
    }
    let mut found = members_over_type_closure_impl(db, dispatch, name, from, true);
    found.retain(|candidate| {
        shared::is_extension_property(db, from, candidate)
            && is_kotlin_callable_available_at(db, candidate, from, use_site)
    });
    found
}

/// Resolve extension properties in the lexical scopes of a body.
pub fn resolve_extension_property_in_body<'db>(
    db: &'db dyn Db,
    site: &UseSite<'_, 'db>,
    name: &str,
    facts: &dyn ResolutionFacts<'db>,
    accepts: &dyn Fn(&ResolvedName<'db>) -> bool,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    resolve_extension_property_in_body_for_use(
        db,
        site,
        name,
        vlie_declaration_index::KotlinApiUseSite::Read,
        facts,
        accepts,
    )
}

/// Like [`resolve_extension_property_in_body`], checking Kotlin API
/// availability for `use_site`.
pub fn resolve_extension_property_in_body_for_use<'db>(
    db: &'db dyn Db,
    site: &UseSite<'_, 'db>,
    name: &str,
    use_site: vlie_declaration_index::KotlinApiUseSite,
    facts: &dyn ResolutionFacts<'db>,
    accepts: &dyn Fn(&ResolvedName<'db>) -> bool,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    lookup::Lookup {
        db,
        func: site.func,
        body: site.body,
        scope: site.scope,
        imports: site.imports,
        mode: lookup::Mode::ExtensionProperty(use_site),
        accepts: Some(accepts),
        default_imports: true,
    }
    .resolve(name, facts)
}

/// Like [`resolve_name_in_body`], without filtering candidates by visibility,
/// for resolve-then-flag access diagnostics (SPC-0600).
#[expect(
    clippy::too_many_arguments,
    reason = "parameters not yet grouped; #865"
)]
pub fn resolve_name_in_body_any<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    ns: Namespace,
    facts: &dyn ResolutionFacts<'db>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    lookup::Lookup {
        db,
        func,
        body,
        scope,
        imports: file_import_map,
        mode: lookup::Mode::Any(ns),
        accepts: None,
        default_imports: true,
    }
    .resolve(name, facts)
}

// ── resolve_path ─────────────────────────────────────────────────────────────

/// Resolve a multi-segment path (`foo.bar.baz`) left to right.
///
/// Resolves segment 0 in the body scope tower and classifies each remaining
/// segment against the previous segment's resolution, handing off value
/// prefixes to type inference via [`PathResolution::NeedsInference`].
pub fn resolve_path<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    path: &Path,
    facts: &dyn ResolutionFacts<'db>,
) -> PathResolution<'db> {
    let _span = vlie_runtime::phase_spans::enter(vlie_runtime::counters::AnalysisPhase::Resolution);
    crate::counters::PATHS_RESOLVED.incr();
    let Some((first, rest)) = path.segments.split_first() else {
        return PathResolution::Unresolved;
    };

    let from_file = func.file(db);
    let from_package = shared::package_to_string(&file_import_map.package);
    let find = |namespace| {
        resolve_name_in_body(
            db,
            file_import_map,
            func,
            body,
            scope,
            first,
            namespace,
            facts,
        )
    };
    let mut candidates = if rest.is_empty() {
        find(Namespace::Both)
    } else {
        let values = if file_import_map.language.is_kotlin() {
            resolve_kotlin_variable_in_body(db, file_import_map, func, body, scope, first, facts)
        } else {
            find(Namespace::Value)
        };
        if values.is_empty() {
            find(Namespace::Type)
        } else {
            values
        }
    };
    let mut current = match candidates.first().cloned() {
        Some(first_hit) => first_hit,
        None if !rest.is_empty() => {
            ResolvedName::Package(PackageName(Box::new([Name::new(first.as_str())])))
        }
        None => return PathResolution::Unresolved,
    };

    let index = vlie_declaration_index::ScopedTypeIndex::new(db, from_file);
    for (i, seg) in rest.iter().enumerate() {
        match current {
            ResolvedName::Package(pkg) => {
                let joined = shared::join_package(&pkg);
                candidates.clear();
                let class = index
                    .lookup(&joined, seg)
                    .iter()
                    .copied()
                    .find(|&tid| type_is_visible(db, tid, from_file, &from_package))
                    .or_else(|| {
                        vlie_declaration_index::classpath_type_id_from(db, from_file, &joined, seg)
                            .filter(|&tid| type_is_visible(db, tid, from_file, &from_package))
                    })
                    .or_else(|| {
                        vlie_declarations_kotlin::package_type_alias(db, from_file, &joined, seg)
                            .filter(|_| file_import_map.language.is_kotlin())
                            .and_then(|alias| kotlin_scopes::aliased_class(db, from_file, alias))
                    });
                current = match class {
                    Some(class) => ResolvedName::Type(class),
                    None => ResolvedName::Package(extend_package(&pkg, seg)),
                };
            }
            ResolvedName::Type(type_id) => {
                candidates = names_through_type(db, file_import_map, from_file, type_id, seg);
                match candidates.first() {
                    Some(name) => current = name.clone(),
                    None => return PathResolution::Unresolved,
                }
                continue;
            }
            ResolvedName::Local(_)
            | ResolvedName::Captured { .. }
            | ResolvedName::Member { .. }
            | ResolvedName::Extension { .. }
            | ResolvedName::ScriptProperty { .. }
            | ResolvedName::TopLevelFn { .. } => {
                return PathResolution::NeedsInference {
                    resolved_prefix: current,
                    remaining: rest[i..].to_vec().into_boxed_slice(),
                };
            }
            ResolvedName::Error => return PathResolution::Unresolved,
        }
    }

    if candidates.is_empty() {
        if matches!(current, ResolvedName::Package(_)) {
            return PathResolution::Unresolved;
        }
        candidates.push(current);
    }
    PathResolution::Resolved(candidates)
}

/// What `name` names after a class name (`Type.name`): a member or visible
/// nested type. Kotlin checks object/static members and then companion
/// members.
fn names_through_type<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    from: FileId,
    class: TypeId<'db>,
    name: &str,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let from_package = shared::package_to_string(&file_import_map.package);
    if file_import_map.language == Language::Java {
        let members = members_over_type_closure_impl(db, class, name, from, true);
        if !members.is_empty() {
            return members;
        }
        let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
        return match crate::resolve_nested_type_in(db, view, class, name) {
            vlie_declaration_index::NestedLookup::Declared(type_id)
            | vlie_declaration_index::NestedLookup::Inherited { type_id, .. }
                if type_is_visible(db, type_id, from, &from_package) =>
            {
                smallvec![ResolvedName::Type(type_id)]
            }
            _ => SmallVec::new(),
        };
    }
    let mut names: SmallVec<[ResolvedName<'db>; 1]> =
        crate::import_map::members_through_class(db, class, from, name)
            .iter()
            .filter_map(|target| import_target_to_resolved(db, from, target))
            .filter(|found| {
                is_kotlin_callable_available(db, found, from)
                    && is_resolved_name_visible(db, found, from, &from_package, true)
            })
            .collect();
    if names.is_empty()
        && let Some(companion) = vlie_declaration_index::companion_type_id_in(
            db,
            vlie_declaration_index::ClassViewKey::of_file(db, from),
            class,
        )
    {
        names = members_over_type_closure_impl(db, companion, name, from, true);
        names.retain(|found| is_kotlin_callable_available(db, found, from));
    }
    names
}

/// Resolve a simple name where no body is in scope, from a declaration of
/// `from_file` whose enclosing classes are `enclosing`, innermost first: the
/// enclosing classes' members and nested types, then the file's imports,
/// package, and implicit imports.
pub fn resolve_name_in_class<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    from_file: FileId,
    enclosing: &[TypeId<'db>],
    name: &str,
    ns: Namespace,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let _span = vlie_runtime::phase_spans::enter(vlie_runtime::counters::AnalysisPhase::Resolution);
    crate::counters::NAMES_RESOLVED.incr();
    let keep = |c: SmallVec<[ResolvedName<'db>; 1]>| -> SmallVec<[ResolvedName<'db>; 1]> {
        if ns != Namespace::Type {
            shared::filter_variables(db, from_file, c)
        } else {
            c
        }
    };
    let members = members_of_enclosing(db, from_file, enclosing, name, ns, true, false, &|c| {
        keep(shared::filter_ns(c, ns))
    });
    if !members.is_empty() {
        return members;
    }
    let asks = ImportLookup {
        ns,
        enforce_visibility: true,
        default_imports: true,
        use_site: vlie_declaration_index::KotlinApiUseSite::Read,
    };
    resolve_name_via_import_map(db, file_import_map, from_file, name, asks, &keep)
}

fn extend_package(pkg: &PackageName, seg: &SmolStr) -> PackageName {
    let mut segs = pkg.segments().to_vec();
    segs.push(Name::new(seg.as_str()));
    PackageName(segs.into_boxed_slice())
}
