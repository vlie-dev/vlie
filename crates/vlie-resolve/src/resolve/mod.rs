// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `resolve_name_in_body` and `resolve_path` — the primary resolution entry points.
//!
//! Implements the seven-step simple-name resolution tower and segment-by-segment
//! qualified path resolution described in
//! `project/specs/SPC-0600-name-resolution.md`. Both functions
//! collect *all* candidates and leave overload/applicability selection to type
//! inference (issues #135/#136) — resolution owns visibility and scope, inference
//! owns applicability.
//!
//! Neither function takes an `InferenceContext`: that type belongs to the
//! body-walk framework (#135/#136), which does not exist yet. Resolution is
//! purely structural — it never needs an inferred type to walk the scope tower,
//! explicit imports, or class members.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use smallvec::{SmallVec, smallvec};
use smol_str::SmolStr;
use vlie_def::{Name, PackageName};
use vlie_hir::{BindingId, BodyWithSourceMap, FunctionLoc, ImplicitReceiverKind, Path, ScopeIdx};
use vlie_salsa::{Db, DeclOrigin, FileId, Language, TypeId};

use crate::import_map::FileImportMap;
use crate::receivers;
use crate::types::{
    ImportTarget, Namespace, PathResolution, ResolvedName, StarImport, StarImportSource,
};

mod facts;
pub use facts::{ResolutionFacts, SwitchFacts, WrittenFacts};
mod kotlin_scopes;
pub use kotlin_scopes::{package_callable_class, package_class};
mod lookup;
mod shared;
pub mod visible_names;

#[cfg(test)]
mod tests;

// ── Re-exports ──────────────────────────────────────────────────────────────

pub use self::visible_names::visible_names_at;
pub use shared::{is_visible, without_functions};

// ── resolve_name_in_body ─────────────────────────────────────────────────────

/// Resolve a single (unqualified) name visible at `scope` inside `func`.
///
/// Walks the seven-step tower, highest priority first, returning as soon as a
/// step yields at least one namespace-matching candidate:
///
/// 1. Scope tower (locals, parameters) — innermost first.
/// 2. Kotlin implicit receivers (inner scopes before outer scopes).
/// 3. Enclosing class members (including visibility filtering).
/// 4. Explicit file imports.
/// 5. Same-package types.
/// 6. Star imports (on-demand).
/// 7. Implicit imports (`java.lang.*` / `kotlin.*`).
///
/// Steps 6 and 7 are a single walk over `FileImportMap::on_demand`: implicit
/// imports are already appended after explicit star imports when the map is
/// built, so iterating the list in order yields the correct priority.
///
/// Returns an empty vec when nothing matches — never panics, never returns
/// `ResolvedName::Error` (that sentinel is for callers that need to record a
/// failed resolution without an `Option`, not for this function's "not found"
/// case).
///
/// `body` must be the exact [`BodyWithSourceMap`] `scope` was assigned from,
/// and the scope tower is read from it alone, never re-derived from `func`
/// (REQ-9107). Most callers hold it already (an `InferenceContext`'s `bwsm`,
/// or `vlie_hir::function_body(db, func)`, which lowers one body per address,
/// a Kotlin class's initialization body included); a Java class's
/// field-initialization body is the one body no `FunctionLoc` addresses, and
/// its callers pass it with the address of the class's scope. The lookup in
/// the tower reads `body`'s scope index, so it costs the same at any depth of
/// the tree (REQ-7424); a raw index alone cannot distinguish two bodies.
///
/// In a method of a local or anonymous class, the class's inherited members
/// are resolved through the tracked hierarchy queries
/// ([`crate::resolved_superclass`] and [`crate::resolved_interfaces`]).
/// `facts` supplies the inference-dependent facts resolution reads: whether a
/// Java `switch` statement is enhanced by its selector's type (see
/// [`ResolutionFacts`]).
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
/// using [`vlie_def::KotlinApiUseSite::Reference`] so `@get:SinceKotlin` and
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

/// [`resolve_kotlin_variable_in_body`] whatever the visibility from here, so
/// a caller can tell an inaccessible property from a missing one.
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

/// Resolve the **callee** of an invocation (`f(…)`), which JLS §6.5.7.1 looks
/// up in the method namespace: a variable named `f` is not a candidate and,
/// crucially, does not end the walk either.
///
/// byte-buddy's `AbstractElementMatcherTest` declares `protected final String
/// startsWith` and statically imports hamcrest's `startsWith(String)`; the
/// field is a class member, so the plain [`resolve_name_in_body`] tower
/// returned it and never reached the import step — typing
/// `startsWith(startsWith)` as `String` and reporting the enclosing
/// `assertThat` call inapplicable.
///
/// Java only. Kotlin resolves a call by scope first, with the invoke
/// convention making a local or property of function type an ordinary callee
/// candidate that *does* shadow an outer function of the same name (`val f =
/// fun () = …` beside a top-level `fun f()`), so a Kotlin file keeps the
/// ordinary value tower. Falls back to it in Java too, when nothing callable is
/// in scope, so an unresolved call still reports what it found.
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
    pub imports: &'a FileImportMap<'db>,
    pub func: FunctionLoc<'db>,
    pub body: &'a BodyWithSourceMap<'db>,
    pub scope: ScopeIdx<'db>,
}

/// Resolve the callee of a Kotlin call through a receiver, `receiver.f(…)`,
/// that no member of the receiver answers: the extensions named `name` in
/// the nearest scope that has one `accepts` takes for the receiver. A
/// declaration of the name that can't take the receiver hides none further
/// out, so `"a" to 1` finds the library's `to` past a file's own two-argument
/// function `to`.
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

/// Resolve a Kotlin call through declarations and, in both namespaces, classifiers in
/// the first scope whose candidate the inference layer accepts. Classifiers
/// supply constructors to the same level as functions.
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
    .resolve(name, facts)
}

/// The first applicable lexical block of a Kotlin call, including constructors.
/// Captured bindings retain the identity of the declaring body.
fn kotlin_call_locals<'db>(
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
        && std::ptr::eq(site.body, vlie_hir::function_body(db, site.func).as_ref()))
    .then(|| vlie_hir::body_sites(db, site.func));
    let mut declarations: Vec<_> = bindings
        .into_iter()
        .filter_map(|(declaring, binding)| {
            let lexical_scope = scopes.block_scope(declaring)?;
            let level = sites
                .as_ref()
                .and_then(|sites| sites.kotlin.local_declaration_blocks.get(&binding).copied())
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
            .and_then(|sites| sites.local_class_scope(index));
        if let Some(at) = at
            && !local_site
                .is_some_and(|scope| scope.block.contains(at) && scope.declared.start() <= at)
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
        if let Some(class) = vlie_hir::local_class_type_id(db, &site.body.body, site.func, index) {
            let level = local_site.map_or(KotlinCallLevel::Scope(block), |scope| {
                KotlinCallLevel::Block(scope.block)
            });
            declarations.push((block, level, ResolvedName::Type(class)));
        }
    }
    // Written block ranges distinguish nested blocks even when lowering uses
    // the same scope arena entry for both blocks' class declarations.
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
/// the file itself writes or declares at `scope`, those of the nearest with
/// one: every scope but the default imports. kotlinc skips a default import
/// whose receiver doesn't fit a call, so only these name a receiver the
/// call has to fit.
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
    use_site: vlie_def::KotlinApiUseSite,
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
    use_site: vlie_def::KotlinApiUseSite,
) -> bool {
    let Some(sf) = db.lookup_file(from_file) else {
        return true;
    };
    if !sf.language(db).is_kotlin() {
        return true;
    }
    let api = vlie_salsa::kotlin_api_version(db, from_file);
    if let DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. } = owner.origin(db)
        && let Some(members) = vlie_hir::local_or_anon_members(db, owner)
    {
        return members
            .get(member_index as usize)
            .is_none_or(|member| local_member_available_at(db, file, member, api, use_site));
    }
    vlie_def::type_decl_from(db, from_file, owner)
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
    use_site: vlie_def::KotlinApiUseSite,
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
            vlie_def::top_level_fn_api_availability(db, file, item_index)
                .available_at(api, use_site)
        }
        ResolvedName::ScriptProperty { file, item_index } => {
            vlie_def::script_property_api_availability(db, file, item_index)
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
/// reference ([`vlie_def::KotlinApiUseSite::Reference`]).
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
    let use_site = vlie_def::KotlinApiUseSite::Reference;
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
                && !vlie_def::type_alias_api_availability(db, from, *alias)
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
    let view = vlie_def::ClassViewKey::of_file(db, from);
    let check_pkg = |pkg: &str| {
        if let Some(alias) = vlie_def::package_type_alias(db, from, pkg, name)
            && !vlie_def::type_alias_api_availability(db, from, alias).available_at(api, use_site)
        {
            return true;
        }
        if vlie_def::source_package_members(db, from, pkg, name)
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
        vlie_def::classpath_package_members(db, view, pkg, name)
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
                if let Some(alias) = vlie_def::declared_type_alias(db, view, *class, name)
                    && !vlie_def::type_alias_api_availability(db, from, alias)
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
/// ([`vlie_def::KotlinApiUseSite::Read`]).
pub fn is_kotlin_callable_available<'db>(
    db: &'db dyn Db,
    candidate: &ResolvedName<'db>,
    from_file: FileId,
) -> bool {
    is_kotlin_callable_available_at(db, candidate, from_file, vlie_def::KotlinApiUseSite::Read)
}

/// Whether `member` of a local or anonymous class `file` declares is
/// available at `api` for `use_site`.
fn local_member_available_at(
    db: &dyn Db,
    file: FileId,
    member: &vlie_def::MemberItem,
    api: vlie_common::KotlinVersion,
    use_site: vlie_def::KotlinApiUseSite,
) -> bool {
    match member {
        vlie_def::MemberItem::Method(m) => {
            vlie_def::source_api_availability(db, file, &m.annotations).available_at(api, use_site)
        }
        vlie_def::MemberItem::Constructor(c) => {
            vlie_def::source_api_availability(db, file, &c.annotations).available_at(api, use_site)
        }
        vlie_def::MemberItem::Property(p) => {
            vlie_def::source_property_api_availability(db, file, &p.annotations, &p.accessors)
                .available_at(api, use_site)
        }
        vlie_def::MemberItem::EnumConstant(ec) => {
            vlie_def::source_api_availability(db, file, &ec.annotations).available_at(api, use_site)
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
    use_site: vlie_def::KotlinApiUseSite,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    if let Some(members) = vlie_hir::local_or_anon_members(db, dispatch) {
        return members
            .iter()
            .enumerate()
            .filter_map(|(index, member)| {
                let vlie_def::MemberItem::Property(property) = member else {
                    return None;
                };
                if !is_kotlin_member_available(db, dispatch, index as u32, from, use_site) {
                    return None;
                }
                (property.name.as_str() == name && property.receiver_type.is_some()).then_some(
                    ResolvedName::Member {
                        owner: dispatch,
                        member_index: index as u32,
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

/// Resolve extension properties in the lexical scopes of a body. The
/// inference caller searches its typed implicit dispatch receivers first.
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
        vlie_def::KotlinApiUseSite::Read,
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
    use_site: vlie_def::KotlinApiUseSite,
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

/// Like [`resolve_name_in_body`], but does not filter candidates by visibility.
///
/// For callers that need to distinguish "no declaration by this name anywhere
/// in scope" from "found, but access from here is denied" — the two cases
/// [`resolve_name_in_body`] alone cannot tell apart, since an invisible
/// candidate at one step falls through to later steps exactly like a true
/// miss. A caller gets a poison-aware result via
/// `resolve_name_in_body(...)` first; if that returns empty, calling this
/// function reveals whether the emptiness was a real miss (also empty here)
/// or a visibility filter (non-empty here) — see
/// `project/specs/SPC-0600-name-resolution.md`'s
/// Visibility section for the resolve-then-flag contract this implements.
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

/// Resolve a multi-segment path (`foo.bar.baz`) one segment at a time.
///
/// The first segment is resolved as a simple name in `Namespace::Both` (a path
/// prefix may start with a package, a type, or a local/member value). Each
/// further segment is classified against the previous segment's resolution:
///
/// - `Package` → look up a type in that package, in Kotlin a typealias too, or
///   extend the package prefix.
/// - `Type` → look up a static member or a nested type, and in Kotlin a
///   member of the object or of the companion object.
/// - `Local` / `Member` / `Extension` → hand off to type inference via
///   `NeedsInference`, since the remaining segments need the value's type.
/// - `Error` → the whole path is `Unresolved`.
pub fn resolve_path<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    path: &Path,
    facts: &dyn ResolutionFacts<'db>,
) -> PathResolution<'db> {
    let _span = vlie_common::phase_spans::enter(vlie_common::counters::AnalysisPhase::Resolution);
    crate::counters::PATHS_RESOLVED.incr();
    let Some((first, rest)) = path.segments.split_first() else {
        return PathResolution::Unresolved;
    };

    let from_file = func.file(db);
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
    // A qualifier is no function: `Color.Red` beside a function `Color`
    // names the class, and `names.size` beside `fun names()` a property
    // further out. A Java lookup of values takes no method itself.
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
    // Of several candidates for a qualifier only the first is followed.
    let Some(mut current) = candidates.first().cloned() else {
        return PathResolution::Unresolved;
    };

    let index = vlie_def::ScopedTypeIndex::new(db, from_file);
    // `current` is re-classified against each segment in turn; `i` is only used to slice
    // the as-yet-unconsumed remainder (`rest[i..]`, which still includes `seg`) for the
    // `NeedsInference` handoff below.
    for (i, seg) in rest.iter().enumerate() {
        match current {
            ResolvedName::Package(pkg) => {
                let joined = shared::join_package(&pkg);
                candidates.clear();
                let class = index.lookup(&joined, seg).first().copied().or_else(|| {
                    vlie_def::package_type_alias(db, from_file, &joined, seg)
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
        candidates.push(current);
    }
    PathResolution::Resolved(candidates)
}

/// What `name` names after a class name, `Type.name`: a static member or a
/// member type. Kotlin adds the members of an object, whose name is its
/// value, and then those of the class's companion object.
fn names_through_type<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    from: FileId,
    class: TypeId<'db>,
    name: &str,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    if file_import_map.language == Language::Java {
        let members = members_over_type_closure_impl(db, class, name, from, true);
        if !members.is_empty() {
            return members;
        }
        let view = vlie_def::ClassViewKey::of_file(db, from);
        return match crate::resolve_nested_type_in(db, view, class, name) {
            vlie_def::NestedLookup::Declared(type_id)
            | vlie_def::NestedLookup::Inherited { type_id, .. } => {
                smallvec![ResolvedName::Type(type_id)]
            }
            vlie_def::NestedLookup::Absent => SmallVec::new(),
        };
    }
    let from_package = shared::package_to_string(&file_import_map.package);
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
        && let Some(companion) =
            vlie_def::companion_type_id_in(db, vlie_def::ClassViewKey::of_file(db, from), class)
    {
        names = members_over_type_closure_impl(db, companion, name, from, true);
        names.retain(|found| is_kotlin_callable_available(db, found, from));
    }
    names
}

/// Resolve a simple name where no body is in scope, from a declaration of
/// the Java `from_file` whose enclosing classes are `enclosing`, innermost
/// first, as a name in an annotation's element value on a member resolves
/// (JLS 6.5.6.1): the enclosing classes' members, own and inherited, then the
/// file's imports, its package and the implicit `java.lang`. It is the tower
/// of [`resolve_name_in_body`] without the steps a body adds.
pub fn resolve_name_in_class<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    from_file: FileId,
    enclosing: &[TypeId<'db>],
    name: &str,
    ns: Namespace,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let _span = vlie_common::phase_spans::enter(vlie_common::counters::AnalysisPhase::Resolution);
    crate::counters::NAMES_RESOLVED.incr();
    let keep = |c: SmallVec<[ResolvedName<'db>; 1]>| -> SmallVec<[ResolvedName<'db>; 1]> {
        if ns != Namespace::Type {
            shared::filter_variables(db, from_file, c)
        } else {
            c
        }
    };
    let members = members_of_enclosing(db, from_file, enclosing, name, true, false, &|c| {
        keep(shared::filter_ns(c, ns))
    });
    if !members.is_empty() {
        return members;
    }
    let asks = ImportLookup {
        ns,
        enforce_visibility: true,
        default_imports: true,
        use_site: vlie_def::KotlinApiUseSite::Read,
    };
    resolve_name_via_import_map(db, file_import_map, from_file, name, asks, &keep)
}

// ── Step helpers ─────────────────────────────────────────────────────────────

/// Step 1: the binding named `name` of the nearest scope that is `scope` or
/// encloses it and declares one. Bindings declared later in the same scope
/// shadow earlier ones (e.g. re-declaration in a `Block`).
///
/// The body's scope tree answers from its index of the name's declarations
/// ([`vlie_hir::BodyScopes::bindings_named`]), so a lookup costs the same at
/// any depth of the tree, which a Java block deepens at every local it
/// declares (REQ-7424).
///
/// A Java `Pattern` scope that follows a statement holds its bindings only
/// when the statement introduces them into the rest of its block (JLS
/// 6.3.2), which is decided here, and only once the name matches, because
/// the rule reads whether statements can complete normally. The decision
/// walks statements before the scope, so it never asks about this scope
/// again.
fn walk_scope_tower_locals<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    bws: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    facts: &dyn ResolutionFacts<'db>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let is_enhanced = |switch| facts.switch_is_enhanced(db, func, switch);
    crate::completion::local_named_in_force(
        db,
        file_import_map,
        func,
        bws,
        scope,
        name,
        &is_enhanced,
    )
    .map(|binding| smallvec![ResolvedName::Local(binding)])
    .unwrap_or_default()
}

/// Step 2: the members named `name` of the first Kotlin implicit receiver in
/// force at `scope` that has any.
///
/// The receivers are those of `receivers::compute_static_receivers`, the
/// extension receiver and the class dispatch receiver the declaration of the
/// function gives without type inference, as
/// [`receivers::receivers_in_force`] walks them.
///
/// Inner scopes shadow outer scopes. The extension function's own receiver
/// is closer than its enclosing class's dispatch receiver, and has the
/// members its type inherits as well as those it declares (REQ-2524).
///
/// **DSL marker restriction:** as the tower is walked outward, DSL-marker annotation
/// names from already-seen receivers accumulate. An outer receiver whose type has a
/// DSL-marker annotation matching any already-seen marker is silently skipped
/// (hidden). It remains accessible only via explicit `this@label`.
fn walk_implicit_receivers<'db>(
    db: &'db dyn Db,
    site: &UseSite<'_, 'db>,
    name: &str,
    enforce_visibility: bool,
    kotlin_call_classifiers: bool,
    select: &dyn Fn(SmallVec<[ResolvedName<'db>; 1]>) -> SmallVec<[ResolvedName<'db>; 1]>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let from_file = site.func.file(db);
    let from_package = shared::package_to_string(&site.imports.package);
    let static_receivers = receivers::compute_static_receivers(db, site.imports, site.func);
    for receiver in
        receivers::receivers_in_force(db, from_file, site.body, site.scope, &static_receivers)
    {
        let owner = receiver.type_id;
        // A dispatch receiver's inherited members are the enclosing class's,
        // the next step's.
        if receiver.kind == ImplicitReceiverKind::Extension {
            let found: SmallVec<[ResolvedName<'db>; 1]> =
                members_over_type_closure_instance(db, owner, name, from_file, enforce_visibility)
                    .into_iter()
                    .filter(|member| !is_enum_constant_member(db, from_file, member))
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
            continue;
        }
        if kotlin_call_classifiers {
            let found = select(kotlin_class_call_members(
                db,
                owner,
                name,
                from_file,
                enforce_visibility,
            ));
            if !found.is_empty() {
                return found;
            }
            continue;
        }
        let decl = vlie_def::type_decl_from(db, from_file, owner);
        let found: SmallVec<[ResolvedName<'db>; 1]> = decl
            .members_named_in(db, site.imports.language, &Name::new(name))
            .iter()
            .filter(|m| {
                !enforce_visibility
                    || member_is_visible(db, owner, m.member_index, from_file, &from_package)
            })
            .map(|m| ResolvedName::Member {
                owner,
                member_index: m.member_index,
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
/// members, then what it inherits from the types it extends or implements,
/// then the locals of the method declaring it that are in scope where it is
/// declared, which it captures. Empty for any other function.
///
/// `keep` narrows each scope's candidates to the namespace being sought, and a
/// scope left with none hands the search to the next one out, so a member of
/// the other namespace never hides a capture. Each class's direct supertypes
/// come from the tracked hierarchy queries ([`crate::resolved_superclass`] and
/// [`crate::resolved_interfaces`]), and the creating body's enhanced switches
/// come from `facts`.
fn anonymous_class_scope<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    name: &str,
    mode: lookup::Mode,
    facts: &dyn ResolutionFacts<'db>,
    keep: &dyn Fn(SmallVec<[ResolvedName<'db>; 1]>) -> SmallVec<[ResolvedName<'db>; 1]>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    use vlie_hir::InnerClass;
    let enforce_visibility = mode.check_access();
    let kotlin_call_classifiers = mode == lookup::Mode::KotlinCallee(Namespace::Both);
    let Some(class) = func.inner_class(db) else {
        return SmallVec::new();
    };
    let file = func.file(db);
    let creator = vlie_hir::declaring_function(db, func);
    let creator_body = vlie_hir::function_body(db, creator);

    // Each class from this one outward, through the member types enclosing
    // it to the outermost local or anonymous class: its own members, then
    // what it inherits. The outermost one's declaration sets the scope the
    // captures come from.
    let mut outermost = class;
    for layer in class_layers(&creator_body.body, class) {
        let owner = match layer {
            InnerClass::Anonymous(anon_idx) => {
                Some(vlie_hir::anonymous_class_type_id(db, creator, anon_idx))
            }
            InnerClass::Local(local_index) => {
                vlie_hir::local_class_type_id(db, &creator_body.body, creator, local_index)
            }
        };
        if let Some(owner) = owner {
            if file_import_map.language.is_kotlin() && !kotlin_call_classifiers {
                let found = keep(members_over_type_closure_instance(
                    db,
                    owner,
                    name,
                    file,
                    enforce_visibility,
                ));
                if !found.is_empty() {
                    return found;
                }
            }
            let mut found =
                members_over_type_closure_impl(db, owner, name, file, enforce_visibility);
            if kotlin_call_classifiers {
                let package = shared::package_to_string(&file_import_map.package);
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
            let companions = companion_members(db, owner, name, file, enforce_visibility, keep);
            if !companions.is_empty() {
                return companions;
            }
        }
        outermost = layer;
    }

    let scope = capture_scope(&creator_body, outermost);
    let captured = keep(
        walk_scope_tower_locals(
            db,
            file_import_map,
            creator,
            &creator_body,
            scope,
            name,
            facts,
        )
        .into_iter()
        .map(|r| match r {
            ResolvedName::Local(binding) => ResolvedName::Captured {
                owner: creator,
                binding,
            },
            other => other,
        })
        .collect(),
    );
    // A creator that is itself a member of a class declared in a body sits
    // in that class's scopes and its creator's, outward to the item tree's
    // member (JLS 6.3).
    if !captured.is_empty() || creator.inner_class(db).is_none() {
        return captured;
    }
    anonymous_class_scope(db, file_import_map, creator, name, mode, facts, keep)
}

/// The scope of `creator_body` whose locals a class declared in it
/// captures: the scope `outermost`, the outermost local or anonymous class
/// around the body reading them, is declared in, or the body's root when
/// lowering recorded none.
pub fn capture_scope<'db>(
    creator_body: &BodyWithSourceMap<'db>,
    outermost: vlie_hir::InnerClass,
) -> ScopeIdx<'db> {
    use vlie_hir::InnerClass;
    let scope = match outermost {
        InnerClass::Anonymous(index) => creator_body
            .body
            .anonymous_classes
            .get(index as usize)
            .and_then(|info| info.declaration_site.as_ref())
            .and_then(|ptr| creator_body.source_map.expr_map.get(ptr))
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
    pub class: vlie_hir::InnerClass,
    /// The scope at that class's declaration.
    pub scope: ScopeIdx<'db>,
}

/// Where the local or anonymous class `func` is a member of captures the
/// locals of the body declaring it (JLS 6.3, 15.9.5). `None` for a member of
/// a class the item tree declares.
pub fn capture_site<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Option<CaptureSite<'db>> {
    let class = func.inner_class(db)?;
    let owner = vlie_hir::declaring_function(db, func);
    let body = vlie_hir::function_body(db, owner);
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
    while let Some(site) = capture_site(db, inner) {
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
    body: &vlie_hir::Body<'_>,
    class: vlie_hir::InnerClass,
) -> Vec<vlie_hir::InnerClass> {
    use vlie_hir::InnerClass;
    let mut layers = vec![class];
    let InnerClass::Local(mut index) = class else {
        return layers;
    };
    while let Some(info) = body.local_classes.get(index as usize) {
        match (info.parent_local_index, info.parent_anonymous_index) {
            (Some(parent), _) => {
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

/// The name a class member declares, if it declares one.
fn member_name(member: &vlie_def::MemberItem) -> Option<&str> {
    use vlie_def::MemberItem;
    match member {
        MemberItem::Method(m) => Some(m.name.as_str()),
        MemberItem::Field(f) => Some(f.name.as_str()),
        MemberItem::Property(p) => Some(p.name.as_str()),
        MemberItem::EnumConstant(c) => Some(c.name.as_str()),
        MemberItem::Nested(c) => c.name.as_ref().map(|n| n.as_str()),
        MemberItem::Constructor(_) | MemberItem::TypeAlias(_) | MemberItem::Initializer(_) => None,
    }
}

/// Step 3: members of the function's enclosing classes, visibility-filtered.
///
/// A simple name means a member of the innermost enclosing class that has a
/// member of that name, its own or inherited, and only when none has one the
/// next class out (JLS 6.5.6.1, 15.12.1), so a member class's body reaches
/// its enclosing classes' members. `keep` narrows each class's members to the
/// namespace sought, as in [`anonymous_class_scope`].
fn enclosing_class_members<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    name: &str,
    enforce_visibility: bool,
    kotlin_call_classifiers: bool,
    keep: &dyn Fn(SmallVec<[ResolvedName<'db>; 1]>) -> SmallVec<[ResolvedName<'db>; 1]>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    members_of_enclosing(
        db,
        func.file(db),
        &enclosing_type_ids(db, func),
        name,
        enforce_visibility,
        kotlin_call_classifiers,
        keep,
    )
}

/// The members named `name` of the first of `enclosing`, innermost first,
/// that has any, own or inherited.
fn members_of_enclosing<'db>(
    db: &'db dyn Db,
    from_file: FileId,
    enclosing: &[TypeId<'db>],
    name: &str,
    enforce_visibility: bool,
    kotlin_call_classifiers: bool,
    keep: &dyn Fn(SmallVec<[ResolvedName<'db>; 1]>) -> SmallVec<[ResolvedName<'db>; 1]>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let is_kotlin = db
        .lookup_file(from_file)
        .is_some_and(|sf| sf.language(db).is_kotlin());
    for &owner in enclosing {
        if is_kotlin && !kotlin_call_classifiers {
            let found = keep(members_over_type_closure_instance(
                db,
                owner,
                name,
                from_file,
                enforce_visibility,
            ));
            if !found.is_empty() {
                return found;
            }
        }
        let found = keep(if kotlin_call_classifiers {
            kotlin_class_call_members(db, owner, name, from_file, enforce_visibility)
        } else {
            members_over_type_closure_impl(db, owner, name, from_file, enforce_visibility)
        });
        if !found.is_empty() {
            return found;
        }
        let found = companion_members(db, owner, name, from_file, enforce_visibility, keep);
        if !found.is_empty() {
            return found;
        }
        let alias = vlie_def::TypeRef::named([], vlie_def::Name::new(name));
        let found = vlie_def::enclosing_type_alias_named(db, from_file, &[owner], &alias)
            .filter(|&alias| {
                !kotlin_call_classifiers
                    || vlie_def::type_alias_api_availability(db, from_file, alias).available_at(
                        vlie_salsa::kotlin_api_version(db, from_file),
                        vlie_def::KotlinApiUseSite::Read,
                    )
            })
            .and_then(|alias| kotlin_scopes::aliased_class(db, from_file, alias))
            .map(|class| smallvec![ResolvedName::Type(class)])
            .map(keep)
            .unwrap_or_default();
        if !found.is_empty() {
            return found;
        }
    }
    SmallVec::new()
}

/// A Kotlin enclosing class level contains callable members and the
/// constructors of its own or inherited nested classifiers. Visibility and
/// inherited-name hiding are read through the same declaration view as members.
fn kotlin_class_call_members<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: &str,
    from_file: FileId,
    enforce_visibility: bool,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let mut found = members_over_type_closure_impl(db, owner, name, from_file, enforce_visibility);
    let view = vlie_def::ClassViewKey::of_file(db, from_file);
    let nested: SmallVec<[TypeId<'db>; 1]> =
        if let Some(own) = vlie_def::declared_nested_type_id_in(db, view, owner, name) {
            smallvec![own]
        } else {
            crate::inherited_nested_types_in(db, view, owner, name)
                .into_iter()
                .map(|(class, _)| class)
                .collect()
        };
    let package = db
        .lookup_file(from_file)
        .map(|file| shared::package_to_string(&crate::file_import_map(db, file).package))
        .unwrap_or_default();
    found.extend(
        nested
            .into_iter()
            .filter(|&class| {
                !enforce_visibility || type_is_visible(db, class, from_file, package.as_str())
            })
            .map(ResolvedName::Type),
    );
    found
}

/// The members named `name` a Kotlin class's code sees through companion
/// objects: those of the class's own companion, or else of the nearest
/// superclass or interface whose companion has any `keep` leaves, so a call
/// passes over a companion none of whose functions takes it. Kotlin puts a class's
/// companion right after its instance, inside the class around it. Java code
/// reaches a companion by name alone.
fn companion_members<'db>(
    db: &'db dyn Db,
    class: TypeId<'db>,
    name: &str,
    from_file: FileId,
    enforce_visibility: bool,
    keep: &dyn Fn(SmallVec<[ResolvedName<'db>; 1]>) -> SmallVec<[ResolvedName<'db>; 1]>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let kotlin = db
        .lookup_file(from_file)
        .is_some_and(|file| matches!(file.language(db), Language::Kotlin | Language::KotlinScript));
    if !kotlin {
        return SmallVec::new();
    }
    let view = vlie_def::ClassViewKey::of_file(db, from_file);
    let mut seen = rustc_hash::FxHashSet::default();
    let mut level = vec![class];
    while !level.is_empty() {
        let mut above = Vec::new();
        for class in level {
            if !seen.insert(class) {
                continue;
            }
            if let Some(companion) = vlie_def::companion_type_id_in(db, view, class) {
                let found = keep(members_over_type_closure_impl(
                    db,
                    companion,
                    name,
                    from_file,
                    enforce_visibility,
                ));
                if !found.is_empty() {
                    return found;
                }
            }
            above.extend(supertypes_of(db, from_file, class));
        }
        level = above;
    }
    SmallVec::new()
}

/// Visible `ResolvedName::Member` candidates named `name` declared on `owner` or
/// inherited across its transitive supertype closure, filtered by access from
/// `from_file`/`from_package`.
///
/// A member declared directly on `owner` shadows an *inherited member of the
/// same signature* (JLS §8.3/§6.4.1/§8.4.8.1), so `owner`'s own members are
/// collected first and always win. But a same-named, differently-shaped
/// inherited member is not shadowed by an unrelated own declaration — a
/// subclass adding a new overload while still inheriting the original from a
/// superclass/interface is extremely common in real Java (e.g. `Map` declares
/// `get(Object)`; a subclass adding a convenience `get(String, String)`
/// overload does not stop `get(Object)` from being inherited) — so the
/// supertype closure is always walked, not skipped once `owner` has any
/// same-named member. "Same signature" is real (arity, trailing-vararg-ness)
/// read straight from the source item tree for a source-origin member — see
/// `member_arity` — falling back to conservative name-only shadowing
/// (matching this function's pre-fix behavior exactly) for anything whose
/// real arity can't be determined, e.g. a classpath/bytecode member (no
/// per-parameter classpath signature data is modeled yet at all) or a
/// non-method member (field/property/... — these have no overloads to
/// discriminate between in the first place).
///
/// A value name inherited from two unrelated supertypes (two interfaces each
/// declaring `x` with a distinct, both-determined signature) yields two
/// candidates with distinct owners; a diamond (one declaration reached by
/// several paths, or two declarations sharing the same signature) collapses
/// to a single candidate. General-purpose: unlike `enclosing_class_members`,
/// `owner` can be *any* resolved type, not just the type enclosing the
/// current function — e.g. a Kotlin `by`-delegate's own type, for
/// delegate-operator (`getValue`/`setValue`/`provideDelegate`) lookup.
pub fn members_over_type_closure<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: &str,
    from_file: FileId,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let mut found = members_over_type_closure_impl(db, owner, name, from_file, true);
    found.retain(|candidate| is_kotlin_callable_available(db, candidate, from_file));
    found
}

/// Like [`members_over_type_closure`], without filtering candidates by
/// visibility, for resolve-then-flag access diagnostics.
pub fn members_over_type_closure_any<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: &str,
    from_file: FileId,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let mut found = members_over_type_closure_impl(db, owner, name, from_file, false);
    found.retain(|candidate| is_kotlin_callable_available(db, candidate, from_file));
    found
}

/// Whether a subtype of `owner` inherits its member `member`: every member
/// but a static method of an interface, which belongs to that interface
/// alone (JLS 8.4.8, 9.4.1), so `Gauge.builder` never reaches the
/// `Meter.builder` of an interface `Gauge` extends. Each walk that collects a
/// type's members from its supertypes asks this. A private member is not
/// inherited either (JLS 8.2), but a walk still finds it to report the access
/// error javac gives when nothing else of its name is in scope, so that rule
/// is the access check's.
pub fn is_inherited<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    member: &vlie_def::MemberDecl,
) -> bool {
    !(matches!(member.kind, vlie_def::MemberDeclKind::Method { .. })
        && member.modifiers.contains(vlie_def::Modifiers::STATIC)
        && vlie_def::type_decl(db, owner).kind(db).is_interface_like())
}

/// Whether `subtype` inherits `member` declared on its supertype `owner`
/// (JLS 8.4.8, 9.2, 9.4.1): excludes static methods of an interface, and when
/// `subtype` is an interface (`Interface` or `AnnotationDecl`) excludes
/// non-`public` members of class supertypes (`protected Object.clone()` and
/// `Object.finalize()`), because under JLS 9.2 an interface implicitly declares
/// only `Object`'s `public` instance methods.
pub fn is_inherited_by<'db>(
    db: &'db dyn Db,
    subtype: TypeId<'db>,
    owner: TypeId<'db>,
    member: &vlie_def::MemberDecl,
) -> bool {
    if !is_inherited(db, owner, member) {
        return false;
    }
    let subtype_is_interface = is_interface_type(db, subtype);
    if subtype_is_interface {
        let owner_is_interface = is_interface_type(db, owner);
        if !owner_is_interface
            && (member.visibility != vlie_def::Visibility::Public
                || member.modifiers.contains(vlie_def::Modifiers::STATIC))
        {
            return false;
        }
    }
    true
}

/// Whether `tid` is an interface or annotation declaration, including local
/// interfaces declared inside a body.
fn is_interface_type<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> bool {
    if matches!(tid.origin(db), DeclOrigin::Local { .. }) {
        return vlie_hir::local_class_item(db, tid).is_some_and(|class| {
            matches!(
                class.kind,
                vlie_def::ClassKind::Interface | vlie_def::ClassKind::AnnotationDecl
            )
        });
    }
    matches!(
        vlie_def::type_decl(db, tid).kind(db),
        vlie_def::DeclKind::Interface
            | vlie_def::DeclKind::FunInterface
            | vlie_def::DeclKind::AnnotationDecl
    )
}

/// Visibility, modifiers, and method flag of member `member_index` on `tid`
/// for closure inheritance checks, handling both `type_decl` and body-local
/// declarations uniformly.
fn closure_member_flags<'db>(
    db: &'db dyn Db,
    from_file: FileId,
    tid: TypeId<'db>,
    member_index: u32,
) -> Option<(vlie_def::Visibility, vlie_def::Modifiers, bool)> {
    if matches!(
        tid.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        let members = vlie_hir::local_or_anon_members(db, tid)?;
        return match members.get(member_index as usize)? {
            vlie_def::MemberItem::Method(f) => Some((f.visibility, f.modifiers, true)),
            vlie_def::MemberItem::Field(f) => Some((f.visibility, f.modifiers, false)),
            vlie_def::MemberItem::Property(p) => Some((p.visibility, p.modifiers, false)),
            vlie_def::MemberItem::EnumConstant(_) => Some((
                vlie_def::Visibility::Public,
                vlie_def::Modifiers::STATIC | vlie_def::Modifiers::FINAL,
                false,
            )),
            vlie_def::MemberItem::Nested(c) => Some((c.visibility, c.modifiers, false)),
            _ => None,
        };
    }
    let m = vlie_def::type_decl_from(db, from_file, tid).member(db, member_index)?;
    let is_method = matches!(m.kind, vlie_def::MemberDeclKind::Method { .. });
    Some((m.visibility, m.modifiers, is_method))
}

/// How a [`MemberShape`] keys a parameter's class.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ParamKeys {
    /// By the class it names: a source parameter through its declaring
    /// file's import map, a class file's by its binary name (REQ-7933).
    Resolved,
    /// By its simple name, for the static imports `file_import_map` itself
    /// resolves: reading a declaring file's import map there would make the
    /// query depend on itself whenever two files import each other's
    /// members statically.
    Written,
    /// What [`ParamKeys::Written`] becomes for the closure of a class file's
    /// class, whose supertypes are class files too: a class file names each
    /// parameter's class in full, so `a.Arg` and `b.Arg` stay apart without
    /// an import map.
    ClassFile,
}

use vlie_def::FieldScope as ClosureFieldScope;

/// [`members_over_type_closure`], filtered by access only when
/// `enforce_visibility` is set.
pub(crate) fn members_over_type_closure_impl<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: &str,
    from_file: FileId,
    enforce_visibility: bool,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    members_over_type_closure_with_scope(
        db,
        owner,
        name,
        from_file,
        enforce_visibility,
        ParamKeys::Resolved,
        ClosureFieldScope::Any,
    )
}

/// Like [`members_over_type_closure_impl`], but excludes `static` fields and
/// enum entries before shadowing, so an instance receiver sees inherited
/// instance fields even when a subclass declares a same-named static field.
fn members_over_type_closure_instance<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: &str,
    from_file: FileId,
    enforce_visibility: bool,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    members_over_type_closure_with_scope(
        db,
        owner,
        name,
        from_file,
        enforce_visibility,
        ParamKeys::Resolved,
        ClosureFieldScope::InstanceOnly,
    )
}

/// [`members_over_type_closure_impl`] with the parameter keys `keys` names.
pub(crate) fn members_over_type_closure_keyed<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: &str,
    from_file: FileId,
    enforce_visibility: bool,
    keys: ParamKeys,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    members_over_type_closure_with_scope(
        db,
        owner,
        name,
        from_file,
        enforce_visibility,
        keys,
        ClosureFieldScope::Any,
    )
}

fn members_over_type_closure_with_scope<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: &str,
    from_file: FileId,
    enforce_visibility: bool,
    keys: ParamKeys,
    field_scope: ClosureFieldScope,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let key = MemberClosureKey::new(
        db,
        owner,
        SmolStr::new(name),
        from_file,
        enforce_visibility,
        keys,
        field_scope,
    );
    member_closure(db, key)
        .iter()
        .map(|m| ResolvedName::Member {
            owner: m.owner,
            member_index: m.member_index,
        })
        .collect()
}

/// A member a closure walk keeps: the type that declares it and its index
/// among that type's members. Every name [`member_closure`] finds is a
/// member, so the memo holds only these and
/// [`members_over_type_closure_keyed`] spells each as a
/// [`ResolvedName::Member`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, salsa::SalsaValue)]
struct ClosureMember<'db> {
    owner: TypeId<'db>,
    member_index: u32,
}

/// One member closure's inputs: the type, the member name, the file the
/// members are read from, whose package declaration gives the package
/// access is judged from, whether access filters them, how a parameter's
/// class keys a member's shape, and whether static Java fields are included.
#[salsa::interned(debug)]
struct MemberClosureKey<'db> {
    #[returns(clone)]
    owner: TypeId<'db>,
    #[returns(ref)]
    name: SmolStr,
    #[returns(clone)]
    from_file: FileId,
    #[returns(clone)]
    enforce_visibility: bool,
    #[returns(clone)]
    keys: ParamKeys,
    #[returns(clone)]
    field_scope: ClosureFieldScope,
}

/// Size [`member_closure`]'s memos for `budget`, from its declared `lru` of
/// 1024: eight times a per-file query's, because one body asks for many
/// members; and the visible-name lists' (see
/// [`visible_names::set_memo_capacity`]).
pub(crate) fn set_memo_capacity(db: &mut dyn Db, budget: vlie_common::MemoBudget) {
    if let Some(cap) = budget.capacity(1024, 64) {
        member_closure::set_lru_capacity(db, cap);
    }
    lookup::set_memo_capacity(db, budget);
    visible_names::set_memo_capacity(db, budget);
}

/// The members of a name over a type's supertype closure, memoized: every
/// call naming one member of a type from one file reads the same closure,
/// and walking it compares each inherited member's shape with every one
/// claimed before it.
///
/// No query cycle runs through it: it reads declarations, supertypes and,
/// for [`ParamKeys::Resolved`], the declaring files' import maps, and the
/// import map asks it only with [`ParamKeys::Written`], which reads no
/// import map. It evaluates no constant, so the cycle that
/// `source_field_constant` recovers from, two fields whose initializers
/// read each other, passes through it only as a completed call.
#[salsa::tracked(lru = 1024, returns(clone))]
fn member_closure<'db>(db: &'db dyn Db, key: MemberClosureKey<'db>) -> Arc<[ClosureMember<'db>]> {
    let owner = key.owner(db);
    let name = key.name(db).as_str();
    let from_file = key.from_file(db);
    // The file's own package declaration, which its import map also takes:
    // the item tree reads no import map, so this keeps the closure off the
    // cycle `ParamKeys::Written` avoids.
    let from_package = db
        .lookup_file(from_file)
        .map(|sf| shared::package_to_string(&vlie_def::queries::file_header(db, sf).package))
        .unwrap_or_default();
    let from_package = from_package.as_str();
    let enforce_visibility = key.enforce_visibility(db);
    let field_scope = key.field_scope(db);
    let keys = match key.keys(db) {
        ParamKeys::Written if matches!(owner.origin(db), DeclOrigin::Bytecode) => {
            ParamKeys::ClassFile
        }
        keys => keys,
    };
    let root_subst = Substitution::default();
    let own = visible_members_of(
        db,
        owner,
        name,
        from_file,
        from_package,
        enforce_visibility,
        keys,
        field_scope,
        &root_subst,
    );

    // Real (arity, trailing-vararg) shapes already claimed, seeded from
    // `owner`'s own declarations, which always win outright (so `own`'s own
    // entries never suppress one another). `any_seen` additionally records
    // whether *anything* of this name has been claimed yet at all, for the
    // conservative (undetermined-shape) fallback below.
    //
    // Tracked one flag per [`MemberNamespace`] — JLS §6.5.6.1 (bare-name
    // expressions always resolve to a field, never a method) keeps fields
    // and methods in separate namespaces, so a class declaring its own
    // method `invocationListeners(...)` must not shadow an inherited
    // *field* `invocationListeners` of the same name (or vice versa): they
    // are different members, not competing overloads. One flag shared by
    // both namespaces would let either kind blot out the
    // other, so `for (InvocationListener l : invocationListeners)` — the
    // inherited `protected List<InvocationListener> invocationListeners`
    // field, hidden behind a same-named `invocationListeners(...)` method
    // the subclass itself also declares — resolved to nothing at all
    // (J06005 "cannot find method 'iterator'").
    let mut out: SmallVec<[Option<ClosureMember<'db>>; 1]> = SmallVec::new();
    // What the walk has claimed of each known shape, one entry per shape;
    // see [`ShapeClaim`].
    let mut claims: rustc_hash::FxHashMap<Shape, ShapeClaim<'db>> =
        rustc_hash::FxHashMap::default();
    let mut any_seen: [bool; 3] = [false, false, false];
    let owner_is_interface = is_interface_type(db, owner);
    for (ns, sig, resolved) in own {
        any_seen[ns.idx()] = true;
        if let Some(shape) = sig {
            let claim = claims.entry(shape).or_default();
            if ns == MemberNamespace::Method && !owner_is_interface {
                claim.by_class = true;
                if closure_member_flags(db, from_file, owner, resolved.member_index).is_some_and(
                    |(_, modifiers, _)| {
                        !modifiers.contains(vlie_def::Modifiers::ABSTRACT)
                            && !modifiers.contains(vlie_def::Modifiers::STATIC)
                    },
                ) {
                    claim.by_concrete_class = true;
                }
            }
            claim.seen[ns.idx()] = true;
        }
        out.push(Some(resolved));
    }

    // Breadth-first, level by level, walking the *entire* closure — not just
    // the first level that yields a new candidate. A member declared at a
    // shallower level shadows a same-shape (or undetermined-shape) one at a
    // deeper level (JLS §8.3/§6.4.1) *regardless* of whether the shallower
    // one is a class or an interface: the overwhelmingly common case this
    // guards is a class `implements` an interface it also concretely
    // overrides — the class's own superclass-chain declaration (found at a
    // shallow level) is the *same member* the interface declares further
    // down the closure, not a second, competing overload. That shadowing is
    // enforced per-candidate via `claims`/`any_seen` below, which is why
    // the walk can safely continue past a level with new candidates instead
    // of stopping there outright — stopping unconditionally instead
    // shadowed a *differently-shaped* deeper overload by simple name alone
    // whenever a shallower level happened to introduce any new shape at all
    // (`List` extends both `Seq`, declaring `iterator(int)`, and — one level
    // further, through `Traversable` — the unrelated no-arg `iterator()`;
    // finding `iterator(int)` at the shallow level stopped the walk before
    // it ever reached `iterator()`, leaving the 0-arg call with no matching
    // candidate at all). Two candidates found at the *same* level are only
    // kept as two when their shapes differ (a genuine ambiguity, e.g. two
    // unrelated interfaces each declaring differently-shaped `name`
    // overloads) — checked against a snapshot of shapes claimed *before*
    // this level, so same-level siblings never suppress one another,
    // matching how `owner`'s own batch above is seeded.
    //
    // A field hides every field of its name that its class's supertypes
    // declare, whatever its access (JLS 8.3), so the fields a path through
    // the closure can reach end at the first type on it that declares one:
    // javac's `Resolve.findField` returns at that type, with an access error
    // when the walk can't see the field, and otherwise recurses into the
    // superclass and each interface, keeping a field found on another path
    // over the access error. Each frontier entry carries whether a type on
    // its path declared a field of the name, and an entry so marked yields
    // no field. elasticsearch's `TransportMasterNodeAction` declares a
    // private `logger` that hides `TransportAction`'s protected one from its
    // subclasses, while jetty's `ResourceFactoryInternals.LifeCycle` still
    // sees `ResourceFactory.LOG` through an interface beside
    // `AbstractLifeCycle`, whose private `LOG` hides nothing on that path.
    //
    // `visited` maps each type walked to whether its fields were hidden
    // then; a type first reached on a hiding path is walked again for its
    // fields alone when a path that hides nothing reaches it later.
    let mut visited: rustc_hash::FxHashMap<TypeId<'db>, bool> = rustc_hash::FxHashMap::default();
    visited.insert(owner, false);
    // Field hiding: in Java (JLS 8.3) a declared field hides every supertype
    // field of the same name; in Kotlin (FIR JavaClassUseSiteMemberScope),
    // a declared instance field hides inherited Java fields of the same name
    // while inherited Kotlin properties survive.
    let is_java = db
        .lookup_file(from_file)
        .is_some_and(|sf| sf.language(db) == Language::Java);
    let hiding = enforce_visibility;
    let owner_hides = hiding && declares_field_named(db, from_file, owner, name, field_scope);
    let mut frontier: Vec<(TypeId<'db>, Substitution, bool)> =
        supertype_edges_of(db, from_file, owner, keys, &root_subst)
            .into_iter()
            .map(|(tid, subst)| (tid, subst, owner_hides))
            .collect();
    let mut level = 0;
    while !frontier.is_empty() {
        // Each entry carries `(ns, sig, resolved, is_interface, is_concrete_class_method)`.
        let mut level_new: Vec<(MemberNamespace, MemberShape, ClosureMember<'db>, bool, bool)> =
            Vec::new();
        let mut next: Vec<(TypeId<'db>, Substitution, bool)> = Vec::new();
        for (tid, subst, fields_hidden) in frontier {
            let fields_only = match visited.get(&tid) {
                None => false,
                Some(true) if !fields_hidden => true,
                Some(_) => continue,
            };
            visited.insert(tid, fields_hidden);
            let tid_is_interface = is_interface_type(db, tid);
            let hides_supertypes = fields_hidden
                || (hiding && declares_field_named(db, from_file, tid, name, field_scope));
            for (ns, sig, r) in visible_members_of(
                db,
                tid,
                name,
                from_file,
                from_package,
                enforce_visibility,
                keys,
                field_scope,
                &subst,
            ) {
                let walked = match ns {
                    MemberNamespace::Value => {
                        !fields_hidden
                            || (!is_java
                                && is_kotlin_property_member(
                                    db,
                                    from_file,
                                    r.owner,
                                    r.member_index,
                                ))
                    }
                    MemberNamespace::ExtensionProperty => !fields_hidden || !is_java,
                    MemberNamespace::Method => !fields_only,
                };
                if !walked {
                    continue;
                }
                // A supertype's private member is no member of `owner` (JLS
                // 8.2), even where the code could access it, as a nested
                // class's from its anonymous subclass in the same top-level
                // class: javac's access check fails it for that site, so the
                // simple name reads on to the enclosing class's field.
                let mut is_concrete_class_method = false;
                if let Some((visibility, modifiers, is_method)) =
                    closure_member_flags(db, from_file, tid, r.member_index)
                {
                    let interface_static_method = is_method
                        && modifiers.contains(vlie_def::Modifiers::STATIC)
                        && tid_is_interface;
                    let non_public_object_member = owner_is_interface
                        && !tid_is_interface
                        && (visibility != vlie_def::Visibility::Public
                            || modifiers.contains(vlie_def::Modifiers::STATIC));
                    if interface_static_method
                        || non_public_object_member
                        || (enforce_visibility && visibility == vlie_def::Visibility::Private)
                    {
                        continue;
                    }
                    if ns == MemberNamespace::Method && !tid_is_interface {
                        // JLS 8.4.8.3: only a `public` concrete superclass
                        // method can override a `public` interface method.
                        is_concrete_class_method = visibility == vlie_def::Visibility::Public
                            && !modifiers.contains(vlie_def::Modifiers::ABSTRACT)
                            && !modifiers.contains(vlie_def::Modifiers::STATIC);
                    }
                }
                let claim = sig.as_ref().and_then(|shape| claims.get(shape));
                if ns == MemberNamespace::Method
                    && tid_is_interface
                    && claim.is_some_and(|c| c.by_concrete_class)
                {
                    continue;
                }
                // Only interfaces claimed the shape, and none of them is
                // related to `tid`, so no method kept overrides `tid`'s.
                let beside_unrelated = ns == MemberNamespace::Method
                    && tid_is_interface
                    && claim.is_some_and(|c| {
                        !c.by_class
                            && !c.interface_entries.is_empty()
                            && c.interface_entries.iter().all(|&(_, earlier)| {
                                earlier != tid
                                    && !reaches_supertype(db, from_file, keys, earlier, tid)
                                    && !reaches_supertype(db, from_file, keys, tid, earlier)
                            })
                    });
                let shadowed = match &sig {
                    // Field hiding follows each inheritance path independently (JLS 8.3).
                    // The path flag already removed declarations hidden on this path.
                    // Kotlin property overrides still shadow supertype properties via `any_seen`.
                    _ if is_java && hiding && ns == MemberNamespace::Value => {
                        out.iter().flatten().any(|seen| seen == &r)
                    }
                    Some(_) => claim.is_some_and(|c| c.seen[ns.idx()]) && !beside_unrelated,
                    None => any_seen[ns.idx()],
                };
                if !shadowed {
                    level_new.push((ns, sig, r, tid_is_interface, is_concrete_class_method));
                } else if ns == MemberNamespace::Method
                    && !owner_is_interface
                    && is_concrete_class_method
                    && sig.is_some()
                    && !claim.is_some_and(|c| c.by_class)
                {
                    // A concrete superclass method overrides any shallower
                    // interface method of the same shape (JLS 8.4.8), even
                    // when the superclass does not implement the interface.
                    level_new.push((ns, sig, r, false, true));
                } else if ns == MemberNamespace::Method
                    && let Some(shape) = &sig
                    && let Some(claim) = claims.get_mut(shape)
                    && let Some((position, earlier)) = claim.claimed_by
                    && earlier != tid
                    && out[position].is_some()
                    && reaches_supertype(db, from_file, keys, tid, earlier)
                {
                    out[position] = Some(r);
                    claim.claimed_by = Some((position, tid));
                    for (_, claimer) in &mut claim.interface_entries {
                        if *claimer == earlier {
                            *claimer = tid;
                        }
                    }
                }
            }
            next.extend(
                supertype_edges_of(db, from_file, tid, keys, &subst)
                    .into_iter()
                    .map(|(next_tid, next_subst)| (next_tid, next_subst, hides_supertypes)),
            );
        }
        level += 1;
        // A class method of this level claims its shape for classes, and a
        // concrete one evicts the interface methods of its shape claimed on
        // an earlier level and keeps out those of this one.
        for (ns, sig, _, tid_is_interface, is_concrete_class_method) in &level_new {
            if *ns == MemberNamespace::Method
                && !*tid_is_interface
                && let Some(shape) = sig
            {
                let mark = |claim: &mut ShapeClaim<'db>, out: &mut SmallVec<_>| {
                    claim.by_class = true;
                    if *is_concrete_class_method {
                        claim.by_concrete_class = true;
                        claim.concrete_class_level = Some(level);
                        for (pos, _) in std::mem::take(&mut claim.interface_entries) {
                            out[pos] = None;
                        }
                    }
                };
                match claims.get_mut(shape) {
                    Some(claim) => mark(claim, &mut out),
                    None => mark(claims.entry(shape.clone()).or_default(), &mut out),
                }
            }
        }
        for (ns, sig, r, tid_is_interface, _) in level_new {
            if ns == MemberNamespace::Method
                && tid_is_interface
                && let Some(shape) = &sig
                && claims
                    .get(shape)
                    .is_some_and(|c| c.concrete_class_level == Some(level))
            {
                continue;
            }
            any_seen[ns.idx()] = true;
            let pos = out.len();
            if let Some(shape) = sig {
                let claim = claims.entry(shape).or_default();
                if ns == MemberNamespace::Method {
                    claim.claimed_by = Some((pos, r.owner));
                    if tid_is_interface {
                        claim.interface_entries.push((pos, r.owner));
                    }
                }
                claim.seen[ns.idx()] = true;
            }
            out.push(Some(r));
        }
        frontier = next;
    }
    out.into_iter().flatten().collect()
}

/// A member's key in a closure walk: its optional Kotlin extension receiver
/// type, arity, trailing-vararg flag, and erased parameter classes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Shape {
    receiver: Option<smol_str::SmolStr>,
    arity: usize,
    is_vararg: bool,
    params: Vec<smol_str::SmolStr>,
}

/// What a closure walk has claimed of one [`Shape`], in
/// [`members_over_type_closure_keyed`].
#[derive(Default)]
struct ShapeClaim<'db> {
    /// Whether a member of the shape was claimed, per [`MemberNamespace`].
    seen: [bool; 3],
    /// The inherited method the shape was first claimed by, as its position
    /// in the walk's output and its declaring type. A method a shallower
    /// path reaches first is still overridden by one a subtype of its
    /// declaring type declares further down (JLS 8.4.8, 9.4.1):
    /// `GenericNode`'s `ancestors()` overrides `Node`'s even where another
    /// interface reaches `Node` in fewer steps, and the overriding one
    /// replaces it.
    claimed_by: Option<(usize, TypeId<'db>)>,
    /// Whether a class method, concrete or abstract, claimed the shape, so a
    /// closer abstract class method still hides a deeper concrete one.
    by_class: bool,
    /// Whether a concrete class method claimed the shape: a concrete
    /// instance method inherited from a superclass overrides any method of
    /// the same erased signature from a superinterface, even when the
    /// superclass doesn't implement that interface (JLS 8.4.8, BUG-1002).
    by_concrete_class: bool,
    /// The level of the walk on which a concrete class method claimed the
    /// shape, whose interface methods of the shape it keeps out.
    concrete_class_level: Option<usize>,
    /// The inherited interface methods kept for the shape, each as its
    /// position in the walk's output and its declaring type. A deeper or
    /// same-level concrete superclass method evicts them all. An interface
    /// method of the shape that none of their types extends, and that
    /// extends none of them, is overridden by none of them and inherited
    /// beside them (JLS 9.4.1), so the call's selection reads every one and
    /// picks among them by return type (JLS 15.12.2.5).
    interface_entries: Vec<(usize, TypeId<'db>)>,
}

/// Whether `sup` is a proper supertype of `sub`, through the supertype
/// clauses as `from` reads them.
fn reaches_supertype<'db>(
    db: &'db dyn Db,
    from: FileId,
    keys: ParamKeys,
    sub: TypeId<'db>,
    sup: TypeId<'db>,
) -> bool {
    let root = Substitution::default();
    let mut seen = rustc_hash::FxHashSet::default();
    let mut stack = vec![sub];
    while let Some(t) = stack.pop() {
        for (s, _) in supertype_edges_of(db, from, t, keys, &root) {
            if s == sup {
                return true;
            }
            if seen.insert(s) && seen.len() < MAX_SUPERTYPE_WALK {
                stack.push(s);
            }
        }
    }
    false
}

/// A bound on the types [`reaches_supertype`] walks, far beyond any real
/// hierarchy.
const MAX_SUPERTYPE_WALK: usize = 4096;

/// Whether `tid` declares a field named `name`, whatever its access.
fn declares_field_named<'db>(
    db: &'db dyn Db,
    from_file: FileId,
    tid: TypeId<'db>,
    name: &str,
    field_scope: ClosureFieldScope,
) -> bool {
    if matches!(
        tid.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        return vlie_hir::local_or_anon_members(db, tid).is_some_and(|members| {
            members.iter().any(|m| match m {
                vlie_def::MemberItem::Field(f) => {
                    f.name.as_str() == name && field_scope.allows_field(f.modifiers)
                }
                _ => false,
            })
        });
    }
    let language = db
        .lookup_file(from_file)
        .map_or(Language::Java, |file| file.language(db));
    vlie_def::source_facade_parts(db, tid)
        .into_iter()
        .any(|part| {
            vlie_def::type_decl_from(db, from_file, part)
                .members_named_in(db, language, &Name::new(name))
                .iter()
                .any(|m| {
                    matches!(m.kind, vlie_def::MemberDeclKind::Field { .. })
                        && field_scope.allows_field(m.modifiers)
                })
        })
}

/// Whether `member_index` of `owner` is a Kotlin property (as opposed to a
/// Java field or enum constant).
fn is_kotlin_property_member<'db>(
    db: &'db dyn Db,
    from_file: FileId,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    if matches!(
        owner.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        return vlie_hir::local_or_anon_members(db, owner).is_some_and(|members| {
            matches!(
                members.get(member_index as usize),
                Some(vlie_def::MemberItem::Property(_))
            )
        });
    }
    vlie_def::type_decl_from(db, from_file, owner)
        .member(db, member_index)
        .is_some_and(|m| matches!(m.kind, vlie_def::MemberDeclKind::Property { .. }))
}

/// The member namespaces a bare name can occupy (JLS §6.5.6.1 plus Kotlin
/// extension properties): a value expression using a simple name resolves to
/// a field/property, never a method of the same name, and an ordinary
/// field/property never shadows a Kotlin extension property (or vice versa).
#[derive(Clone, Copy, PartialEq, Eq)]
enum MemberNamespace {
    Method,
    Value,
    ExtensionProperty,
}

impl MemberNamespace {
    fn idx(self) -> usize {
        match self {
            MemberNamespace::Method => 0,
            MemberNamespace::Value => 1,
            MemberNamespace::ExtensionProperty => 2,
        }
    }
}

/// Direct super-types (superclass + interfaces) of `tid`, as the
/// compilation of `from` reads it (ADR-0571): for a Kotlin reader, a mapped
/// Java class has its Kotlin class first ([`crate::kotlin_side`]), whose
/// members it inherits. Local and anonymous classes read the tracked
/// hierarchy queries.
fn supertypes_of<'db>(db: &'db dyn Db, from: FileId, tid: TypeId<'db>) -> Vec<TypeId<'db>> {
    if matches!(
        tid.origin(db),
        vlie_salsa::DeclOrigin::Local { .. } | vlie_salsa::DeclOrigin::Anonymous { .. }
    ) {
        return crate::hierarchy::resolved_direct_supertypes(db, tid).into_vec();
    }
    let view = vlie_def::ClassViewKey::of_file(db, from);
    let supertypes = crate::direct_supertypes_in(db, view, tid);
    let mut v: Vec<_> = crate::kotlin_side(db, view, tid).into_iter().collect();
    v.extend(supertypes.interfaces.iter().copied());
    v.extend(supertypes.superclass);
    v
}

/// `tid`'s own class type parameters, substituted through the inheritance
/// chain so far, keyed by the substituted type parameter's position in its
/// *declaring* class — see [`member_arity`]'s `erase` closure, the only
/// consumer.
type Substitution = rustc_hash::FxHashMap<u16, smol_str::SmolStr>;

/// Direct super-types of `tid`, each paired with the [`Substitution`] valid
/// for erasing a member declared directly on it (JLS §8.4.2: an override is
/// matched against the erasure of the inherited signature *after*
/// substituting the type arguments the subtype's `extends`/`implements`
/// clause actually supplies — not the declaring class's own, unrelated
/// bound). `subst` is the substitution already valid at `tid`, used to
/// resolve a supertype argument that is itself `tid`'s own type parameter
/// rather than a concrete type, so the composition threads all the way from
/// the original query root down to whatever level is being visited.
fn supertype_edges_of<'db>(
    db: &'db dyn Db,
    from: FileId,
    tid: TypeId<'db>,
    keys: ParamKeys,
    subst: &Substitution,
) -> Vec<(TypeId<'db>, Substitution)> {
    if matches!(
        tid.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        return body_supertype_edges_of(db, from, tid, keys, subst);
    }
    let decl = vlie_def::type_decl_from(db, from, tid);
    let view = vlie_def::ClassViewKey::of_file(db, from);
    let kotlin_side = crate::kotlin_side(db, view, tid);
    supertypes_of(db, from, tid)
        .into_iter()
        .map(|next| {
            // A mapped class takes the type arguments of its Java class,
            // position for position, and no clause states them.
            if kotlin_side == Some(next) {
                return (next, subst.clone());
            }
            let mut next_subst = Substitution::default();
            for (i, arg) in decl.supertype_type_args(db, next).iter().enumerate() {
                if let Some(key) = erase_supertype_arg(db, arg, keys, subst) {
                    next_subst.insert(i as u16, key);
                }
            }
            (next, next_subst)
        })
        .collect()
}

/// Direct supertype edges for a local or anonymous class, extracting any
/// written type arguments from its HIR supertype clauses so generic superclass
/// overrides (e.g. `new AbstractArrayEncoder<String[]>()`) deduplicate while
/// honoring shadowed body-local, method, and enclosing-class type parameters.
fn body_supertype_edges_of<'db>(
    db: &'db dyn Db,
    from: FileId,
    tid: TypeId<'db>,
    keys: ParamKeys,
    subst: &Substitution,
) -> Vec<(TypeId<'db>, Substitution)> {
    let (super_refs, own_tps) = crate::hierarchy::body_supertype_type_refs(db, tid);
    let enclosing_tps = crate::hierarchy::body_enclosing_type_params(db, tid);
    let cls_tps: Vec<(&str, &[vlie_def::TypeRef])> = own_tps
        .iter()
        .map(|tp| (tp.name.as_str(), &*tp.bounds))
        .collect();
    let method_tps: Vec<(&str, &[vlie_def::TypeRef])> = enclosing_tps
        .iter()
        .map(|(name, bounds)| (name.as_str(), &**bounds))
        .collect();
    let named = |tr: &vlie_def::TypeRef| {
        if keys != ParamKeys::Resolved {
            return None;
        }
        crate::hierarchy::body_resolve_type_ref(db, tid, tr)
            .map(|resolved| class_key(&resolved.fqn(db)))
    };

    supertypes_of(db, from, tid)
        .into_iter()
        .map(|next| {
            let next_fqn = next.fqn(db);
            let next_simple = next_fqn.class_path.last().map(smol_str::SmolStr::as_str);
            let mut next_subst = Substitution::default();
            for sr in &super_refs {
                let vlie_def::TypeRef::Named {
                    name, type_args, ..
                } = sr.unannotated()
                else {
                    continue;
                };
                let matches_next = crate::hierarchy::body_resolve_type_ref(db, tid, sr)
                    .map_or(Some(name.as_str()) == next_simple, |resolved| {
                        resolved == next || resolved.fqn(db) == next_fqn
                    });
                if !matches_next {
                    continue;
                }
                for (i, arg) in type_args.iter().enumerate() {
                    if !matches!(arg.unannotated(), vlie_def::TypeRef::Wildcard { .. }) {
                        // Own type parameters shadow enclosing method/class type
                        // parameters (JLS §6.3), so pass `cls_tps` (with `subst`)
                        // and `method_tps` cleanly: `erased_param_key` checks
                        // `method_type_params` first, so skip any enclosing param
                        // shadowed by `own_tps`.
                        let visible_enclosing: Vec<(&str, &[vlie_def::TypeRef])> = method_tps
                            .iter()
                            .copied()
                            .filter(|(n, _)| !cls_tps.iter().any(|(own, _)| own == n))
                            .collect();
                        let key =
                            erased_param_key(arg, &visible_enclosing, &cls_tps, subst, &named);
                        next_subst.insert(i as u16, key);
                    }
                }
                break;
            }
            (next, next_subst)
        })
        .collect()
}

/// Erases one type argument `tid` supplies to a supertype's own type
/// parameter (see [`vlie_def::SupertypeTypeArg`]) to the same
/// [`type_ref_shape_key`]-style name key `member_arity` uses, or `None` when
/// it can't be determined (an unresolved/wildcard argument, or a reference
/// back to a type parameter the caller's own `subst` has no entry for —
/// e.g. the walk's root class used raw, with a genuinely free parameter of
/// its own). The caller falls back to the declaring class's bound in that
/// case, exactly as if no substitution info existed at all.
fn erase_supertype_arg<'db>(
    db: &'db dyn Db,
    arg: &vlie_def::SupertypeTypeArg<'db>,
    keys: ParamKeys,
    subst: &Substitution,
) -> Option<smol_str::SmolStr> {
    match arg {
        vlie_def::SupertypeTypeArg::OwnTypeParam(idx) => subst.get(idx).cloned(),
        vlie_def::SupertypeTypeArg::Concrete(tid, ..) => match keys {
            ParamKeys::Resolved | ParamKeys::ClassFile => Some(class_key(&tid.fqn(db))),
            ParamKeys::Written => tid.fqn(db).class_path.last().cloned(),
        },
        vlie_def::SupertypeTypeArg::Stated { ty, .. } => erase_supertype_arg(db, ty, keys, subst),
        // The same keys `type_ref_shape_key` gives an array and a primitive.
        vlie_def::SupertypeTypeArg::Array(element) => erase_supertype_arg(db, element, keys, subst)
            .map(|key| smol_str::SmolStr::new(format!("[{key}"))),
        vlie_def::SupertypeTypeArg::Primitive(p) => Some(smol_str::SmolStr::new(format!("{p:?}"))),
        vlie_def::SupertypeTypeArg::Function {
            receiver,
            params,
            suspend,
            ..
        } => {
            let arity = usize::from(receiver.is_some()) + params.len() + usize::from(*suspend);
            match keys {
                ParamKeys::Resolved | ParamKeys::ClassFile => Some(smol_str::format_smolstr!(
                    "kotlin.jvm.functions.Function{arity}"
                )),
                ParamKeys::Written => Some(smol_str::format_smolstr!("Function{arity}")),
            }
        }
        vlie_def::SupertypeTypeArg::EnclosingTypeParam { .. }
        | vlie_def::SupertypeTypeArg::Extends(_)
        | vlie_def::SupertypeTypeArg::Super(_)
        | vlie_def::SupertypeTypeArg::Wildcard
        | vlie_def::SupertypeTypeArg::Unresolved => None,
    }
}

/// A method's real (arity, trailing-vararg) shape, or `None` when it can't be
/// determined — see [`member_signature`].
type MemberShape = Option<Shape>;

/// How [`type_ref_shape_key`] names a class type: its canonical name where
/// the declaring context resolves it, `None` to fall back to the written
/// simple name.
type NamedKey<'a> = &'a dyn Fn(&vlie_def::TypeRef) -> Option<smol_str::SmolStr>;

/// A class's key in a [`MemberShape`]: its package and its nesting joined by
/// `.`, as a class file names it (`com.fasterxml.jackson.core.JsonParser.Feature`).
fn class_key(fqn: &vlie_salsa::FqName) -> smol_str::SmolStr {
    let mut key = fqn.package.to_string();
    for segment in fqn.class_path.iter() {
        if !key.is_empty() {
            key.push('.');
        }
        key.push_str(segment);
    }
    smol_str::SmolStr::new(key)
}

/// The key of a class type a class file names: its qualifier, which is its
/// package and its enclosing classes, then its own name. `None` for a class
/// of the unnamed package, which keys by its simple name.
fn bytecode_named_key(tr: &vlie_def::TypeRef) -> Option<smol_str::SmolStr> {
    let vlie_def::TypeRef::Named {
        qualifier, name, ..
    } = tr.unannotated()
    else {
        return None;
    };
    if qualifier.is_empty() {
        return None;
    }
    let mut key = qualifier
        .iter()
        .map(|segment| segment.as_str())
        .collect::<Vec<_>>()
        .join(".");
    key.push('.');
    key.push_str(name.as_str());
    Some(smol_str::SmolStr::new(key))
}

/// A generics-erasure-agnostic fingerprint of a parameter's declared type,
/// for shadowing's same-signature comparison: the class it names, ignoring
/// type arguments and nullability. A class keys by its canonical name where
/// `named` resolves it, because a simple name alone is shared by unrelated
/// classes: jackson's `CBORFactory.configure(CBORParser.Feature, boolean)`
/// keyed the same as its superclass's `configure(JsonParser.Feature,
/// boolean)`, so it hid it, and javac hides only an override (JLS 8.4.8).
/// Two overloads that differ only in *arity* look identical under this key
/// when their fixed prefix matches, which is fine: full arity is still
/// compared alongside this separately.
fn type_ref_shape_key(tr: &vlie_def::TypeRef, named: NamedKey<'_>) -> smol_str::SmolStr {
    use vlie_def::TypeRef;
    match tr {
        TypeRef::Named { name, .. } => {
            named(tr).unwrap_or_else(|| smol_str::SmolStr::new(name.as_str()))
        }
        TypeRef::TypeVariable { name, .. } => smol_str::SmolStr::new(name.as_str()),
        // A primitive keys by its keyword, which no class can be named, so
        // `put(long, long)` and `put(Long, Long)` are two shapes.
        TypeRef::Primitive(p) => smol_str::SmolStr::new(format!("{p:?}").to_lowercase()),
        TypeRef::Array { element, .. } => {
            smol_str::SmolStr::new(format!("[{}", type_ref_shape_key(element, named)))
        }
        TypeRef::Function { .. } => smol_str::SmolStr::new("<fn>"),
        TypeRef::Wildcard { .. } => smol_str::SmolStr::new("?"),
        TypeRef::Annotated { inner, .. } | TypeRef::DefinitelyNonNull(inner) => {
            type_ref_shape_key(inner, named)
        }
        TypeRef::Intersection(parts) => smol_str::SmolStr::new(
            parts
                .iter()
                .map(|part| type_ref_shape_key(part, named))
                .collect::<Vec<_>>()
                .join("&"),
        ),
        TypeRef::Error => smol_str::SmolStr::new("<error>"),
    }
}

/// Visible member candidates, each paired with its
/// [`MemberShape`], named `name` declared directly in `owner` (not
/// inherited), filtered by access from `from_file`/`from_package`. A Kotlin
/// multi-file facade class declares the members of every part, each a member
/// of its own part (see [`vlie_def::source_facade_parts`]).
#[expect(
    clippy::too_many_arguments,
    reason = "parameters not yet grouped; #865"
)]
fn visible_members_of<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: &str,
    from_file: vlie_common::FileId,
    from_package: &str,
    enforce_visibility: bool,
    keys: ParamKeys,
    field_scope: ClosureFieldScope,
    subst: &Substitution,
) -> SmallVec<[(MemberNamespace, MemberShape, ClosureMember<'db>); 1]> {
    let mut found = SmallVec::new();
    let language = db
        .lookup_file(from_file)
        .map_or(Language::Java, |file| file.language(db));
    if matches!(
        owner.origin(db),
        vlie_salsa::DeclOrigin::Local { .. } | vlie_salsa::DeclOrigin::Anonymous { .. }
    ) {
        if let Some(members) = vlie_hir::local_or_anon_members(db, owner) {
            for (i, m) in members.iter().enumerate() {
                if member_name(m) != Some(name) {
                    continue;
                }
                let in_scope = match m {
                    vlie_def::MemberItem::Field(f) => field_scope.allows_field(f.modifiers),
                    vlie_def::MemberItem::Property(p) => {
                        field_scope.allows_property(vlie_def::DeclKind::Class, p.modifiers)
                    }
                    vlie_def::MemberItem::EnumConstant(_) => {
                        field_scope != ClosureFieldScope::InstanceOnly
                    }
                    _ => true,
                };
                if !in_scope {
                    continue;
                }
                let ns = match m {
                    vlie_def::MemberItem::Method(_) => MemberNamespace::Method,
                    vlie_def::MemberItem::Property(p) if p.receiver_type.is_some() => {
                        MemberNamespace::ExtensionProperty
                    }
                    _ => MemberNamespace::Value,
                };
                let shape = match ns {
                    MemberNamespace::Method | MemberNamespace::ExtensionProperty => {
                        member_arity(db, from_file, owner, i as u32, keys, subst)
                    }
                    MemberNamespace::Value => None,
                };
                found.push((
                    ns,
                    shape,
                    ClosureMember {
                        owner,
                        member_index: i as u32,
                    },
                ));
            }
        }
        return found;
    }
    for part in vlie_def::source_facade_parts(db, owner) {
        let decl = vlie_def::type_decl_from(db, from_file, part);
        let part_fqn = part.fqn(db);
        let part_file = decl_source_file(db, part);
        found.extend(
            decl.members_named_in(db, language, &Name::new(name))
                .iter()
                .filter(|m| {
                    if !field_scope.allows_member(decl.kind(db), m) {
                        return false;
                    }
                    // A class file's member follows the access its class
                    // file states, so a package-private method of a library
                    // superclass in another package is no member here and
                    // doesn't shadow a static import of its name, as javac's
                    // `Resolve.selectBest` skips a symbol that isn't
                    // `isInheritedIn` the site.
                    !enforce_visibility
                        || match part_file {
                            Some(of) => is_visible(
                                db,
                                m.visibility,
                                of,
                                &part_fqn.package,
                                from_file,
                                from_package,
                            ),
                            None => {
                                visible_by_origin(db, part, m.visibility, from_file, from_package)
                            }
                        }
                })
                .map(|m| {
                    let ns = match m.kind {
                        vlie_def::MemberDeclKind::Method { .. } => MemberNamespace::Method,
                        vlie_def::MemberDeclKind::Property {
                            receiver_type_index: Some(_),
                            ..
                        } => MemberNamespace::ExtensionProperty,
                        _ => MemberNamespace::Value,
                    };
                    (
                        ns,
                        member_signature(db, from_file, part, m, keys, subst),
                        ClosureMember {
                            owner: part,
                            member_index: m.member_index,
                        },
                    )
                }),
        );
    }
    found
}

/// `m`'s real (arity, trailing-vararg) shape for the shadowing decision in
/// [`members_over_type_closure_impl`] — `None` when it can't be determined
/// (see [`member_arity`] and the non-method-kind case below), in which case
/// the caller falls back to conservative name-only shadowing.
fn member_signature<'db>(
    db: &'db dyn Db,
    from: FileId,
    owner: TypeId<'db>,
    m: &vlie_def::MemberDecl,
    keys: ParamKeys,
    subst: &Substitution,
) -> MemberShape {
    if !matches!(
        m.kind,
        vlie_def::MemberDeclKind::Method { .. }
            | vlie_def::MemberDeclKind::Property {
                receiver_type_index: Some(_),
                ..
            }
    ) {
        return None;
    }
    member_arity(db, from, owner, m.member_index, keys, subst)
}

/// One parameter's shadowing key under JLS §8.4.2 erasure.
///
/// A parameter written as a type *variable* keys as that variable's erasure,
/// never as the letter: a method's own type parameter erases to its first
/// declared bound (or `Object`), and a class type parameter to whatever the
/// subtype's `extends`/`implements` clause substituted for it along the walk
/// (`subst`), falling back to its own first bound the same way. Anything else
/// keys structurally ([`type_ref_shape_key`]).
///
/// Shared by [`member_arity`] and [`bytecode_member_arity`] so a source
/// override and the bytecode method it overrides key identically. They did
/// not: the bytecode side keyed a method type variable by its written name,
/// so `ESTestCase.assertThat(T, Matcher<? super T>)` and Lucene's inherited
/// `assertThat(T, Matcher<? extends T>)` were two shapes, neither shadowed
/// the other, and every one of elasticsearch's 109,150 call sites reported a
/// spurious J11006 ambiguity.
fn erased_param_key(
    tr: &vlie_def::TypeRef,
    method_type_params: &[(&str, &[vlie_def::TypeRef])],
    cls_type_params: &[(&str, &[vlie_def::TypeRef])],
    subst: &Substitution,
    named: NamedKey<'_>,
) -> SmolStr {
    // An unbounded type variable erases to `java.lang.Object`, keyed as the
    // declaring context keys that name, so it matches a parameter written
    // `Object` there.
    let bound_key = |bounds: &[vlie_def::TypeRef]| match bounds.first() {
        Some(bound) => type_ref_shape_key(bound, named),
        None => type_ref_shape_key(
            &vlie_def::TypeRef::Named {
                qualifier: Box::new([vlie_def::Name::new("java"), vlie_def::Name::new("lang")]),
                name: vlie_def::Name::new("Object"),
                type_args: Box::new([]),
                qualifier_args: Box::default(),
                nullable: vlie_types::Nullability::Unknown,
            },
            named,
        ),
    };
    let (vlie_def::TypeRef::Named { name, .. } | vlie_def::TypeRef::TypeVariable { name, .. }) =
        tr.unannotated()
    else {
        return type_ref_shape_key(tr, named);
    };
    if let Some((_, bounds)) = method_type_params.iter().find(|(n, _)| *n == name.as_str()) {
        return bound_key(bounds);
    }
    match cls_type_params
        .iter()
        .enumerate()
        .find(|(_, (n, _))| *n == name.as_str())
    {
        Some((idx, (_, bounds))) => subst
            .get(&(idx as u16))
            .cloned()
            .unwrap_or_else(|| bound_key(bounds)),
        None => type_ref_shape_key(tr, named),
    }
}

/// Real `(arity, trailing-vararg, per-param type-name keys)` shape of the
/// method or constructor at `owner`'s `member_index`, read directly from the
/// source item tree.
///
/// The type-name keys ([`type_ref_shape_key`]) matter as much as arity for
/// shadowing: two overloads sharing the same *arity* are still genuinely
/// different members when their parameter *types* differ (`assertThat(T)`
/// vs. `assertThat(Boolean)` are both arity 1) — treating arity alone as
/// "the shape" made a subclass's single-overload override of a multi-
/// overload inherited method (`assertThat`'s 8 arity-1 siblings) shadow
/// *every* same-arity sibling, not just the one it actually overrides,
/// silently dropping the other 7 from the candidate set entirely.
///
/// `MemberDeclKind::Method`/`Constructor`'s own `params` field names a
/// source member's parameters but not their types, and is empty for a
/// bytecode member (see `BytecodeTypeDecl`'s stub mapping), so `MemberDecl`
/// alone cannot answer this; the parameter types live in the raw item tree
/// for a source-origin type.
///
/// `None` if `member_index` doesn't land on a `Method`/`Constructor` item.
/// Delegates to [`bytecode_member_arity`] for a non-source `owner`.
fn member_arity<'db>(
    db: &'db dyn Db,
    from: FileId,
    owner: TypeId<'db>,
    member_index: u32,
    param_keys: ParamKeys,
    subst: &Substitution,
) -> Option<Shape> {
    let file = match owner.origin(db) {
        DeclOrigin::Source(f) => f,
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => {
            // A local class may declare type parameters of its own, which
            // key as their erasure as a member class's do; an anonymous
            // class declares none (JLS 15.9.5).
            let local_class = match owner.origin(db) {
                DeclOrigin::Local { .. } => Some(vlie_hir::local_class_item(db, owner)?),
                _ => None,
            };
            let members = match &local_class {
                Some(class) => class.members.clone(),
                None => vlie_hir::local_or_anon_members(db, owner)?,
            };
            let member = members.get(member_index as usize)?;
            let (params, receiver_type): (&[vlie_def::ParamItem], Option<&vlie_def::TypeRef>) =
                match member {
                    vlie_def::MemberItem::Method(f) => (&f.params, f.receiver_type.as_ref()),
                    vlie_def::MemberItem::Constructor(c) => (&c.params, None),
                    vlie_def::MemberItem::Property(p) if p.receiver_type.is_some() => {
                        (&[], p.receiver_type.as_ref())
                    }
                    _ => return None,
                };
            let is_vararg = params
                .last()
                .is_some_and(|p| p.modifiers.contains(vlie_def::Modifiers::VARARG));
            let mut method_tps: Vec<(&str, &[vlie_def::TypeRef])> = match member {
                vlie_def::MemberItem::Method(f) => f
                    .type_params
                    .iter()
                    .map(|tp| (tp.name.as_str(), &*tp.bounds))
                    .collect(),
                vlie_def::MemberItem::Property(p) => p
                    .type_params
                    .iter()
                    .map(|tp| (tp.name.as_str(), &*tp.bounds))
                    .collect(),
                _ => Vec::new(),
            };
            let cls_tps: Vec<(&str, &[vlie_def::TypeRef])> = local_class
                .iter()
                .flat_map(|class| class.type_params.iter())
                .map(|tp| (tp.name.as_str(), &*tp.bounds))
                .collect();
            let enclosing_tps = crate::hierarchy::body_enclosing_type_params(db, owner);
            for (name, bounds) in &enclosing_tps {
                let name = name.as_str();
                if !method_tps.iter().any(|(n, _)| *n == name)
                    && !cls_tps.iter().any(|(n, _)| *n == name)
                {
                    method_tps.push((name, &**bounds));
                }
            }
            let named = |tr: &vlie_def::TypeRef| {
                if param_keys != ParamKeys::Resolved {
                    return None;
                }
                crate::hierarchy::body_resolve_type_ref(db, owner, tr)
                    .map(|tid| class_key(&tid.fqn(db)))
            };
            let receiver =
                receiver_type.map(|r| erased_param_key(r, &method_tps, &cls_tps, subst, &named));
            let keys = params
                .iter()
                .map(|p| erased_param_key(&p.type_ref, &method_tps, &cls_tps, subst, &named))
                .collect();
            return Some(Shape {
                receiver,
                arity: params.len(),
                is_vararg,
                params: keys,
            });
        }
        _ => return bytecode_member_arity(db, from, owner, member_index, param_keys, subst),
    };
    let source_file = db.lookup_file(file)?;
    let tree =
        vlie_def::declarations_in(db, vlie_def::ClassViewKey::of_file(db, from), source_file);
    let owner_fqn = owner.fqn(db);

    let cls = vlie_def::class_item_for_fqn(tree, &owner_fqn)?;
    let member = cls.members.get(member_index as usize)?;
    let (params, receiver_type): (&[vlie_def::ParamItem], Option<&vlie_def::TypeRef>) = match member
    {
        vlie_def::MemberItem::Method(f) => (&f.params, f.receiver_type.as_ref()),
        vlie_def::MemberItem::Constructor(c) => (&c.params, None),
        vlie_def::MemberItem::Property(p) if p.receiver_type.is_some() => {
            (&[], p.receiver_type.as_ref())
        }
        _ => return None,
    };
    let is_vararg = params
        .last()
        .is_some_and(|p| p.modifiers.contains(vlie_def::Modifiers::VARARG));
    let method_tps: Vec<(&str, &[vlie_def::TypeRef])> = match member {
        vlie_def::MemberItem::Method(f) => f
            .type_params
            .iter()
            .map(|tp| (tp.name.as_str(), &*tp.bounds))
            .collect(),
        vlie_def::MemberItem::Property(p) => p
            .type_params
            .iter()
            .map(|tp| (tp.name.as_str(), &*tp.bounds))
            .collect(),
        _ => Vec::new(),
    };
    let cls_tps: Vec<(&str, &[vlie_def::TypeRef])> = cls
        .type_params
        .iter()
        .map(|tp| (tp.name.as_str(), &*tp.bounds))
        .collect();
    // A class a parameter names keys by the class it resolves to in the
    // declaring class's scope, as a class file names it.
    let map = (param_keys == ParamKeys::Resolved).then(|| crate::file_import_map(db, source_file));
    let named = |tr: &vlie_def::TypeRef| {
        let map = map.as_ref()?;
        crate::receivers::resolve_type_ref_to_id_in_class_scope(db, map, tr, &owner_fqn.class_path)
            .map(|tid| class_key(&tid.fqn(db)))
    };
    let receiver = receiver_type.map(|r| erased_param_key(r, &method_tps, &cls_tps, subst, &named));
    let keys = params
        .iter()
        .map(|p| erased_param_key(&p.type_ref, &method_tps, &cls_tps, subst, &named))
        .collect();
    Some(Shape {
        receiver,
        arity: params.len(),
        is_vararg,
        params: keys,
    })
}

/// Real `(arity, trailing-vararg, per-param type-name keys)` shape of a
/// bytecode-declared method/constructor — the bytecode counterpart of
/// [`member_arity`]'s source-declaration walk above, read from the decoded
/// stub signature via `member_param_type_refs` instead of the item tree.
///
/// Without this, every bytecode candidate's shape was `None`, and the
/// shadowing fallback for an undeterminable shape (`None => any_seen`) then
/// treated any bytecode overload as shadowed the moment *anything* of that
/// name had already been found at a shallower supertype level — regardless
/// of real arity. Byte Buddy's `InjectionClassLoader` (source) declares its
/// own 2-arg `defineClass(String, byte[])`, one level above the *unrelated*
/// 3/4/5-arg `defineClass` overloads `java.lang.ClassLoader` (bytecode)
/// declares; a `MultipleParentClassLoader` bare call to the real 4-arg
/// overload saw only the shallow 2-arg one, reporting a spurious "expects 2
/// arguments but 4 were provided" (J11001).
///
/// Vararg detection takes a trailing array-typed parameter as variable
/// arity rather than reading the `ACC_VARARGS` flag.
///
/// A parameter naming one of the *method's own* type parameters erases to
/// that parameter's first declared bound, or `Object` — the same rule
/// [`member_arity`] applies on the source side, and the one JLS §8.4.2
/// compares signatures under. Keying it by the written letter instead made a
/// source override and the bytecode method it overrides key differently
/// whenever the `Signature` attribute preserved the variable's name, so
/// neither shadowed the other and every call reported a spurious J11006
/// ambiguity: elasticsearch's `ESTestCase.assertThat(T, Matcher<? super T>)`
/// against Lucene's inherited `assertThat(T, Matcher<? extends T>)`, on
/// 109,150 call sites.
fn bytecode_member_arity<'db>(
    db: &'db dyn Db,
    from: FileId,
    owner: TypeId<'db>,
    member_index: u32,
    param_keys: ParamKeys,
    subst: &Substitution,
) -> Option<Shape> {
    let decl = vlie_def::type_decl_from(db, from, owner);
    let member = decl.members(db).get(member_index as usize)?.clone();
    let is_ext_prop = matches!(
        member.kind,
        vlie_def::MemberDeclKind::Property {
            receiver_type_index: Some(_),
            ..
        }
    );
    if !is_ext_prop
        && !matches!(
            member.kind,
            vlie_def::MemberDeclKind::Method { .. } | vlie_def::MemberDeclKind::Constructor { .. }
        )
    {
        return None;
    }
    let param_refs = decl.member_param_type_refs(db, member_index);
    let is_vararg = member.modifiers.contains(vlie_def::Modifiers::VARARG);
    let cls_decls = decl.type_params(db);
    let method_decls = decl
        .member_generic_signature(db, member_index)
        .map(|(tps, _)| tps)
        .unwrap_or_default();
    let method_tps: Vec<(&str, &[vlie_def::TypeRef])> = method_decls
        .iter()
        .map(|tp| (tp.name.as_str(), &*tp.bounds))
        .collect();
    let cls_tps: Vec<(&str, &[vlie_def::TypeRef])> = cls_decls
        .iter()
        .map(|tp| (tp.name.as_str(), &*tp.bounds))
        .collect();
    let key_of = |tr: &vlie_def::TypeRef| match param_keys {
        ParamKeys::Resolved | ParamKeys::ClassFile => {
            erased_param_key(tr, &method_tps, &cls_tps, subst, &bytecode_named_key)
        }
        ParamKeys::Written => erased_param_key(tr, &method_tps, &cls_tps, subst, &|_| None),
    };
    let kt_receiver = decl.kotlin_receiver_type(member_index);
    let receiver = kt_receiver.as_ref().map(&key_of);
    let value_params = if is_ext_prop {
        &[][..]
    } else if kt_receiver.is_some() && !param_refs.is_empty() {
        &param_refs[1..]
    } else {
        param_refs.as_ref()
    };
    let keys = value_params.iter().map(&key_of).collect();
    Some(Shape {
        receiver,
        arity: value_params.len(),
        is_vararg,
        params: keys,
    })
}

/// What a lookup through a file's imports asks of them.
#[derive(Clone, Copy)]
pub(super) struct ImportLookup {
    /// The namespace of the name.
    pub(super) ns: Namespace,
    /// Whether a declaration hidden from the file drops out.
    pub(super) enforce_visibility: bool,
    /// Whether a Kotlin file's default imports are a scope.
    pub(super) default_imports: bool,
    /// Which Kotlin API-version bounds apply to the use site.
    pub(super) use_site: vlie_def::KotlinApiUseSite,
}

/// Resolve a simple type name `name` in Kotlin constructor-call position
/// (`C(...)`) through `map`'s imports, package, and star imports, skipping
/// any typealias whose `@SinceKotlin` requirement exceeds `from_file`'s
/// effective Kotlin API version.
pub fn resolve_callable_type_name<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    from_file: FileId,
    name: &str,
) -> Option<TypeId<'db>> {
    resolve_name_via_import_map(
        db,
        map,
        from_file,
        name,
        ImportLookup {
            ns: Namespace::Both,
            enforce_visibility: false,
            default_imports: true,
            use_site: vlie_def::KotlinApiUseSite::Read,
        },
        &|c| shared::filter_ns(c, Namespace::Type),
    )
    .into_iter()
    .find_map(|resolved| match resolved {
        ResolvedName::Type(tid) => Some(tid),
        _ => None,
    })
}

/// Steps 4-7: explicit imports, the declarations of the file's package, then
/// the `on_demand` list (star imports followed by implicit imports, in stored
/// order). A Kotlin file's package and star imports are
/// [`kotlin_scopes::KotlinScopes`]'.
///
/// Each sub-step's candidates are namespace-filtered, and filtered by
/// `keep`, the caller's per-step filter, before the emptiness check, not
/// after the whole cascade: a sub-step that finds something which doesn't
/// match `ns` (e.g. a `Value`-only static-import alias when the caller wants
/// `Namespace::Type`), or only a property where a call wants a function,
/// must fall through to the next sub-step rather than incorrectly stopping
/// the cascade there.
fn resolve_name_via_import_map<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    from_file: FileId,
    name: &str,
    asks: ImportLookup,
    keep: &dyn Fn(SmallVec<[ResolvedName<'db>; 1]>) -> SmallVec<[ResolvedName<'db>; 1]>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let ImportLookup {
        ns,
        enforce_visibility,
        default_imports,
        use_site,
    } = asks;
    let from_package = shared::package_to_string(&map.package);
    if let Some(targets) = map.explicit.get(name) {
        let kotlin_api = map
            .language
            .is_kotlin()
            .then(|| vlie_salsa::kotlin_api_version(db, from_file));
        let results: SmallVec<[ResolvedName<'db>; 1]> = targets
            .iter()
            .filter(|target| {
                if let (Some(api), ImportTarget::TypeAlias(alias)) = (kotlin_api, target)
                    && ns != Namespace::Type
                {
                    return vlie_def::type_alias_api_availability(db, from_file, *alias)
                        .available_at(api, vlie_def::KotlinApiUseSite::Read);
                }
                true
            })
            .filter_map(|target| import_target_to_resolved(db, from_file, target))
            .map(|r| kotlin_scopes::source_facade_member_as_name(db, r))
            .filter(|r| {
                is_kotlin_callable_available_at(db, r, from_file, use_site)
                    && is_resolved_name_visible(db, r, from_file, &from_package, enforce_visibility)
            })
            .collect();
        let results = keep(shared::filter_ns(results, ns));
        if !results.is_empty() {
            return results;
        }
    }

    if map.language.is_kotlin() {
        return kotlin_scopes::KotlinScopes {
            db,
            map,
            from_file,
            from_package: &from_package,
            ns,
            enforce_visibility,
            default_imports,
            use_site,
        }
        .resolve(name, keep);
    }

    let index = vlie_def::ScopedTypeIndex::new(db, from_file);

    let hits = index.lookup(&from_package, name);
    let results = keep(shared::filter_ns(
        hits.iter()
            .map(|t| ResolvedName::Type(*t))
            .filter(|r| {
                is_resolved_name_visible(db, r, from_file, &from_package, enforce_visibility)
            })
            .collect(),
        ns,
    ));
    if !results.is_empty() {
        return results;
    }

    keep(resolve_name_on_demand(
        db,
        map,
        from_file,
        &from_package,
        name,
        ns,
        enforce_visibility,
        &index,
    ))
}

/// What the simple name `name` denotes in the Java file of `map` where no
/// inner scope declares it: its single imports, then the types of its
/// package, then its on-demand imports, then its module imports
/// (JLS 6.4.1, 7.5).
///
/// Unlike a lookup that stops at the first on-demand import with an answer,
/// this gives what every one of them offers, so an import block that makes a
/// name ambiguous has another answer than one that doesn't.
pub fn java_file_scope<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    name: &str,
    ns: Namespace,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let from = map.file;
    let from_package = shared::package_to_string(&map.package);
    let visible =
        |r: &ResolvedName<'db>| is_resolved_name_visible(db, r, from, &from_package, true);
    if let Some(targets) = map.explicit.get(name) {
        let results = shared::filter_ns(
            targets
                .iter()
                .filter_map(|target| import_target_to_resolved(db, from, target))
                .filter(|r| visible(r))
                .collect(),
            ns,
        );
        if !results.is_empty() {
            return results;
        }
    }
    let index = vlie_def::ScopedTypeIndex::new(db, from);
    let package_types = shared::filter_ns(
        index
            .lookup(&from_package, name)
            .iter()
            .map(|t| ResolvedName::Type(*t))
            .filter(|r| visible(r))
            .collect(),
        ns,
    );
    if !package_types.is_empty() {
        return package_types;
    }
    let tier = |on_demand: Vec<StarImport<'db>>, module_on_demand: Vec<StarImport<'db>>| {
        let only = FileImportMap {
            explicit: FxHashMap::default(),
            on_demand,
            first_implicit: 0,
            module_on_demand,
            package: map.package.clone(),
            language: map.language,
            file: from,
            diagnostics: Vec::new(),
        };
        resolve_name_on_demand(db, &only, from, &from_package, name, ns, true, &index)
    };
    let mut found: SmallVec<[ResolvedName<'db>; 1]> = SmallVec::new();
    for star in &map.on_demand {
        for candidate in tier(vec![star.clone()], Vec::new()) {
            if !found.contains(&candidate) {
                found.push(candidate);
            }
        }
    }
    if found.is_empty() {
        return tier(Vec::new(), map.module_on_demand.clone());
    }
    found
}

/// The `on_demand` tiers of [`resolve_name_via_import_map`]: star imports,
/// the implicit imports and module imports.
#[expect(
    clippy::too_many_arguments,
    reason = "parameters not yet grouped; #865"
)]
fn resolve_name_on_demand<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    from_file: FileId,
    from_package: &str,
    name: &str,
    ns: Namespace,
    enforce_visibility: bool,
    index: &vlie_def::ScopedTypeIndex<'db>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    // JLS §7.5.4 imports every accessible static member of the named type, and
    // §15.12.1 collects *every* method with the invoked name that is in scope
    // into one candidate set — so two static-import-on-demand declarations that
    // each contribute an overload of the same name contribute both. Stopping at
    // the first star import that has the name hid the real overload behind
    // whichever one was listed first (lombok's `HandleGetter` star-imports both
    // `HandlerUtil.*` and `JavacHandlerUtil.*`, which declare 4- and 2-argument
    // `toGetterName`). *Method* results therefore accumulate across the whole
    // list.
    //
    // Fields keep first-wins order. A Java type that two on-demand imports
    // make visible under the name is ambiguous (JLS 6.4.1, 7.5.2): no tier
    // answers it, and the use reports J06003 where it is resolved.
    let ambiguous_java_type = map.language == Language::Java
        && ns != Namespace::Value
        && crate::on_demand_types(db, map, name).len() > 1;
    let mut static_methods: SmallVec<[ResolvedName<'db>; 1]> = SmallVec::new();
    for star in &map.on_demand {
        match &star.source {
            StarImportSource::Package(_) if ambiguous_java_type => {}
            StarImportSource::Package(pkg) => {
                let pkg_str = shared::join_package(pkg);
                let hits = index.lookup(&pkg_str, name);
                let results = shared::filter_ns(
                    hits.iter()
                        .map(|t| ResolvedName::Type(*t))
                        .filter(|r| {
                            is_resolved_name_visible(
                                db,
                                r,
                                from_file,
                                from_package,
                                enforce_visibility,
                            )
                        })
                        .collect(),
                    ns,
                );
                if !results.is_empty() {
                    return results;
                }
            }
            StarImportSource::Type(type_id) => {
                // JLS 7.5.2: a Java non-static type-import-on-demand
                // (`import pkg.Cls.*;`) imports accessible member types only,
                // never static methods or fields (which require `import static`,
                // JLS 7.5.4; BUG-1007).
                if !ambiguous_java_type && ns != Namespace::Value {
                    let mut results = shared::filter_ns(
                        members_over_type_closure_impl(
                            db,
                            *type_id,
                            name,
                            from_file,
                            enforce_visibility,
                        ),
                        Namespace::Type,
                    );
                    results.retain(|r| matches!(r, ResolvedName::Type(_)));
                    if !results.is_empty() {
                        return results;
                    }
                }
            }
            StarImportSource::Static(type_id) => {
                // JLS §7.5.4: a static-import-on-demand imports *all*
                // accessible static members of the named type, inherited ones
                // included. Looking only at the type's own declarations left
                // an inherited helper (jackson's `DatabindTestUtil.*` star
                // import, where `q`/`a2q` live on the `JacksonTestUtilBase`
                // superclass) unresolved at every use site.
                let mut results = shared::filter_ns(
                    members_over_type_closure_impl(
                        db,
                        *type_id,
                        name,
                        from_file,
                        enforce_visibility,
                    ),
                    ns,
                );
                // JLS §7.5.4: `import static T.*;` imports only `static`
                // members (fields, methods, and static member types), never
                // instance fields or instance methods of `T`.
                results.retain(|r| is_static_imported_member(db, from_file, r));
                if ambiguous_java_type {
                    results.retain(|r| !matches!(r, ResolvedName::Type(_)));
                }
                if !results.is_empty() && results.iter().all(|r| is_method_member(db, from_file, r))
                {
                    static_methods.extend(results);
                } else if !results.is_empty() {
                    return results;
                }
            }
        }
    }

    // JLS 7.5.5: a type a module import brings in, searched last because
    // every other import shadows it.
    if static_methods.is_empty() && !ambiguous_java_type && ns != Namespace::Value {
        for star in &map.module_on_demand {
            let StarImportSource::Package(pkg) = &star.source else {
                continue;
            };
            let pkg_str = shared::join_package(pkg);
            if let Some(tid) = vlie_def::resolve_type_id_from(db, from_file, &pkg_str, name)
                && (!enforce_visibility || type_is_visible(db, tid, from_file, from_package))
            {
                let results =
                    shared::filter_ns(SmallVec::from_elem(ResolvedName::Type(tid), 1), ns);
                if !results.is_empty() {
                    return results;
                }
            }
        }
    }

    static_methods
}

/// Whether `candidate` may be brought into scope by a Java static import
/// (JLS 7.5.3, 7.5.4) or a Kotlin import of a Java class: a static field,
/// method, enum constant, or a static member type (interfaces, enums,
/// records, and annotation types are
/// implicitly static per JLS §8.5.1 / §9.1.1.3).
pub(super) fn is_static_imported_member<'db>(
    db: &'db dyn Db,
    from: FileId,
    candidate: &ResolvedName<'db>,
) -> bool {
    match *candidate {
        ResolvedName::Member {
            owner,
            member_index,
        } => {
            let decl = vlie_def::type_decl_from(db, from, owner);
            let owner_is_interface = matches!(
                decl.kind(db),
                vlie_def::DeclKind::Interface
                    | vlie_def::DeclKind::FunInterface
                    | vlie_def::DeclKind::AnnotationDecl
            );
            decl.member(db, member_index).is_some_and(|m| match m.kind {
                vlie_def::MemberDeclKind::EnumConstant { .. } => true,
                // Interface fields are implicitly `public static final` (JLS §9.3).
                vlie_def::MemberDeclKind::Field { .. } if owner_is_interface => true,
                _ => m.modifiers.contains(vlie_def::Modifiers::STATIC),
            })
        }
        ResolvedName::Type(tid) => {
            let decl = vlie_def::type_decl_from(db, from, tid);
            !decl.kind(db).is_class_like()
                || decl.modifiers(db).contains(vlie_def::Modifiers::STATIC)
        }
        _ => true,
    }
}

/// Whether `candidate` is an enum constant. Enum entries are static members of
/// their enum class and are not accessible through an extension receiver.
fn is_enum_constant_member<'db>(
    db: &'db dyn Db,
    from: FileId,
    candidate: &ResolvedName<'db>,
) -> bool {
    let ResolvedName::Member {
        owner,
        member_index,
    } = *candidate
    else {
        return false;
    };
    vlie_def::type_decl_from(db, from, owner)
        .member(db, member_index)
        .is_some_and(|m| matches!(m.kind, vlie_def::MemberDeclKind::EnumConstant { .. }))
}

/// Whether `candidate` is a method member, so Java's single-static and
/// star-imported occurrences join into one overload set (JLS §15.12.1).
fn is_method_member<'db>(db: &'db dyn Db, from: FileId, candidate: &ResolvedName<'db>) -> bool {
    let (ResolvedName::Member {
        owner,
        member_index,
    }
    | ResolvedName::Extension {
        receiver: owner,
        member_index,
    }) = *candidate
    else {
        return false;
    };
    // The member index is the reading file's view's (ADR-0679).
    vlie_def::type_decl_from(db, from, owner)
        .member(db, member_index)
        .is_some_and(|m| matches!(m.kind, vlie_def::MemberDeclKind::Method { .. }))
}

/// Whether `candidate` is visible from `from_file`/`from_package`, applying the
/// same [`is_visible`] rule already used for enclosing-class members (step 3)
/// and `resolve_path`'s `Type.member` segment. A Kotlin top-level function
/// follows the same rule by its own visibility, so a private one is visible
/// only in its own file (REQ-2527). Candidates that carry no declaration to
/// check (locals, packages, the `Error` sentinel) are always visible.
/// `enforce_visibility = false` makes every candidate visible, for
/// [`resolve_name_in_body_any`]'s use.
fn is_resolved_name_visible<'db>(
    db: &'db dyn Db,
    candidate: &ResolvedName<'db>,
    from_file: FileId,
    from_package: &str,
    enforce_visibility: bool,
) -> bool {
    if !enforce_visibility {
        return true;
    }
    match *candidate {
        ResolvedName::Type(type_id) => type_is_visible(db, type_id, from_file, from_package),
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => member_is_visible(db, owner, member_index, from_file, from_package),
        ResolvedName::ScriptProperty { file, .. } => file == from_file,
        // Kotlin has no package-private access.
        ResolvedName::TopLevelFn { file, item_index } => {
            vlie_salsa::same_declaring_file(db, file, from_file)
                || match top_level_fn_visibility(db, file, item_index) {
                    Some(vlie_def::Visibility::Private) => false,
                    Some(vlie_def::Visibility::Internal) => {
                        vlie_salsa::can_read_internal(db, from_file, file)
                    }
                    _ => true,
                }
        }
        ResolvedName::Local(_)
        | ResolvedName::Captured { .. }
        | ResolvedName::Package(_)
        | ResolvedName::Error => true,
    }
}

/// The declared visibility of the Kotlin top-level function at `item_index`
/// of `file`, or `None` when no function sits there.
fn top_level_fn_visibility(
    db: &dyn Db,
    file: FileId,
    item_index: u32,
) -> Option<vlie_def::Visibility> {
    let source = db.lookup_file(file)?;
    match vlie_def::queries::item_tree(db, source)
        .items
        .get(item_index as usize)?
    {
        vlie_def::Item::Function(f) => Some(f.visibility),
        _ => None,
    }
}

/// Whether a declaration with `visibility`, in `owner`'s package, is visible
/// from `from_file`/`from_package`, by where `owner` was declared. A source
/// declaration follows [`is_visible`]. A classpath declaration follows the
/// same rule as javac reads it from its class file (REQ-9771): private is
/// never visible to source, and package-private only to the same package
/// name. Anything else, an anonymous or an error type, has no access to
/// enforce.
pub fn visible_by_origin<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    visibility: vlie_def::Visibility,
    from_file: FileId,
    from_package: &str,
) -> bool {
    let package = owner.fqn(db).package;
    match owner.origin(db) {
        DeclOrigin::Source(owner_file) => is_visible(
            db,
            visibility,
            owner_file,
            &package,
            from_file,
            from_package,
        ),
        DeclOrigin::Bytecode => match visibility {
            vlie_def::Visibility::Private => false,
            vlie_def::Visibility::PackagePrivate => package.as_str() == from_package,
            vlie_def::Visibility::Internal => vlie_def::is_friend_archive(
                db,
                vlie_def::ClassViewKey::of_file(db, from_file),
                owner,
            ),
            vlie_def::Visibility::Public | vlie_def::Visibility::Protected => true,
        },
        _ => true,
    }
}

/// Whether the type declaration itself (not a member of it) is visible from
/// `from_file`/`from_package`.
fn type_is_visible<'db>(
    db: &'db dyn Db,
    type_id: TypeId<'db>,
    from_file: FileId,
    from_package: &str,
) -> bool {
    let visibility = vlie_def::type_decl_from(db, from_file, type_id).visibility(db);
    visible_by_origin(db, type_id, visibility, from_file, from_package)
}

/// Whether the member with `member_index` on `owner` is visible from
/// `from_file`/`from_package`. A member the owner doesn't declare has nothing
/// to enforce.
fn member_is_visible<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    member_index: u32,
    from_file: FileId,
    from_package: &str,
) -> bool {
    let Some(member) = vlie_def::type_decl_from(db, from_file, owner).member(db, member_index)
    else {
        return true;
    };
    visible_by_origin(db, owner, member.visibility, from_file, from_package)
}

/// The declaration an import brings in, a typealias as the class it stands
/// for.
fn import_target_to_resolved<'db>(
    db: &'db dyn Db,
    from: FileId,
    target: &ImportTarget<'db>,
) -> Option<ResolvedName<'db>> {
    match target {
        ImportTarget::TypeAlias(alias) => {
            kotlin_scopes::aliased_class(db, from, *alias).map(ResolvedName::Type)
        }
        ImportTarget::Type(t) => Some(ResolvedName::Type(*t)),
        ImportTarget::Member {
            owner,
            member_index,
        } => Some(ResolvedName::Member {
            owner: *owner,
            member_index: *member_index,
        }),
        ImportTarget::Unresolved => None,
    }
}

// ── Utilities ────────────────────────────────────────────────────────────────

/// The `TypeId` of `func`'s top-level enclosing class, or `None` if `func` is
/// nested deeper (see `enclosing_class_members` doc) or has no class owner.
pub(super) fn enclosing_type_id<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Option<TypeId<'db>> {
    enclosing_type_ids(db, func).into_iter().next()
}

/// The classes enclosing `func`, innermost first: the class it is a member
/// of, then each class around that one, out to the top-level class.
pub fn enclosing_type_ids<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Vec<TypeId<'db>> {
    let Some(loc) = func.item_loc(db) else {
        return Vec::new();
    };
    let file = func.file(db);
    let Some(source_file) = db.lookup_file(file) else {
        return Vec::new();
    };
    let tree = vlie_def::queries::item_tree(db, source_file);
    if !matches!(
        tree.items.get(loc.top_level as usize),
        Some(vlie_def::Item::Class(_))
    ) {
        return Vec::new();
    }
    (0..=loc.nesting.len())
        .rev()
        .filter_map(|depth| {
            let prefix = vlie_def::ItemLoc {
                top_level: loc.top_level,
                nesting: loc.nesting[..depth].into(),
            };
            let fqn = vlie_def::compute_fqn(file, tree, &prefix);
            (!fqn.class_path.is_empty()).then(|| TypeId::new(db, DeclOrigin::Source(file), fqn))
        })
        .collect()
}

pub(super) fn decl_source_file<'db>(db: &'db dyn Db, type_id: TypeId<'db>) -> Option<FileId> {
    match type_id.origin(db) {
        DeclOrigin::Source(file) => Some(file),
        _ => None,
    }
}

fn extend_package(pkg: &PackageName, seg: &SmolStr) -> PackageName {
    let mut segs = pkg.segments().to_vec();
    segs.push(Name::new(seg.as_str()));
    PackageName(segs.into_boxed_slice())
}
