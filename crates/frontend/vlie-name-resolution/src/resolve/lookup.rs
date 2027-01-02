// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Simple names used in a scope, including negative answers. A body with
//! many nested declarations pays for the uses in each scope only. Copying
//! the whole visible environment at each declaration would be quadratic.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::{SmallVec, smallvec};
use smol_str::SmolStr;
use vlie_hir_queries::{BodyWithSourceMap, Expr, FunctionLoc, ScopeIdx};
use vlie_salsa::{Db, Language};

use crate::import_map::{FileImportMap, file_import_map};
use crate::types::{Namespace, ResolvedName};

use super::enclosing::{
    MembersAsked, anonymous_class_scope, capture_site, enclosing_type_ids, members_of_enclosing,
    walk_extension_receivers, walk_scope_tower_locals,
};
use super::{ResolutionFacts, kotlin_call_locals, resolve_name_via_import_map, shared};

type Names<'db> = SmallVec<[ResolvedName<'db>; 1]>;
/// Whether a use can take a declaration of its name.
pub(super) type Accepts<'a, 'db> = &'a dyn Fn(&ResolvedName<'db>) -> bool;
type Uses<'db> = FxHashMap<ScopeIdx<'db>, FxHashSet<SmolStr>>;
type Answers<'db> = FxHashMap<SmolStr, Answer<'db>>;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Mode {
    Visible(Namespace),
    /// A Kotlin callable reference `::name`: uses the property's own
    /// `@SinceKotlin` bound alone (`KotlinApiUseSite::Reference`).
    Reference(Namespace),
    /// A Kotlin name read or written with no call: functions are no candidates
    /// and end no level of the lookup.
    KotlinVariable {
        /// Whether a declaration the use can't access is left out.
        access: bool,
        /// Whether the use is a plain assignment write (`x = v`), selecting
        /// setter rather than getter API availability.
        write: bool,
    },
    KotlinCallee(Namespace),
    Any(Namespace),
    JavaCallee,
    /// Kotlin extension properties, which no other mode finds.
    ExtensionProperty(vlie_declaration_index::KotlinApiUseSite),
}

impl Mode {
    pub(super) fn namespace(self) -> Namespace {
        match self {
            Self::Visible(ns) | Self::Reference(ns) | Self::Any(ns) | Self::KotlinCallee(ns) => ns,
            Self::KotlinVariable { .. } | Self::JavaCallee | Self::ExtensionProperty(_) => {
                Namespace::Value
            }
        }
    }

    pub(super) fn check_access(self) -> bool {
        !matches!(
            self,
            Self::Any(_) | Self::KotlinVariable { access: false, .. }
        )
    }

    fn reads_variables(self) -> bool {
        matches!(self, Self::KotlinVariable { .. })
    }

    pub(super) fn api_use_site(self) -> vlie_declaration_index::KotlinApiUseSite {
        match self {
            Self::Reference(_) => vlie_declaration_index::KotlinApiUseSite::Reference,
            Self::KotlinVariable { write: true, .. } => {
                vlie_declaration_index::KotlinApiUseSite::Write
            }
            Self::ExtensionProperty(site) => site,
            _ => vlie_declaration_index::KotlinApiUseSite::Read,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Answer<'db> {
    Local(vlie_hir_queries::BindingId<'db>),
    /// A conditional local is judged at the use. Enclosing local and anonymous
    /// class scopes also take precedence over these reusable layers.
    Outer {
        conditional: bool,
        names: Names<'db>,
    },
}

pub(super) fn set_memo_capacity(db: &mut dyn Db, budget: vlie_core::MemoBudget) {
    if let Some(cap) = budget.capacity(128, 8) {
        body_uses::set_lru_capacity(db, cap);
    }
    if let Some(cap) = budget.capacity(1024, 64) {
        scope_answers::set_lru_capacity(db, cap);
    }
}

// SAFETY: `unsafe(non_salsa_values)` suppresses the generated `SalsaValue`
// retention check for this query's output. The blockers are the `ScopeIdx` key
// of `Uses`, a `la_arena::Idx<T>`, and the `SmolStr` names in its values,
// foreign types Salsa does not implement the trait for, which the orphan rule
// keeps this crate from doing. An `Idx<T>` is a `u32` plus a
// `PhantomData<fn() -> T>` with no borrow, and a `SmolStr` is `'static` and
// owns its bytes. Backdating runs on the map's structural `PartialEq`.
#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
fn body_uses<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<Uses<'db>> {
    let body = vlie_hir_queries::function_body(db, func);
    let mut uses = Uses::default();
    for (id, expr) in body.body.exprs.iter() {
        let name = match expr {
            Expr::Path(path) => path.segments.first(),
            Expr::Call {
                receiver: None,
                method_name,
                ..
            } => Some(method_name),
            _ => None,
        };
        if let Some(name) = name {
            let scope = body
                .scopes
                .expr_scopes
                .get(&id)
                .copied()
                .unwrap_or(body.scopes.root);
            uses.entry(scope).or_default().insert(name.clone());
        }
    }
    Arc::new(uses)
}

// SAFETY: `unsafe(non_salsa_values)` suppresses the generated `SalsaValue`
// retention check for this query's interned `scope` argument and its output.
// The blockers are foreign types Salsa does not implement the trait for, which
// the orphan rule keeps this crate from doing: `la_arena::Idx<T>`, which the
// `ScopeIdx` argument is, as is the `BindingId` of an `Answer::Local` or of a
// `ResolvedName::Local` among an answer's names, and the `SmolStr` that keys
// `Answers`. An `Idx<T>` is a `u32` plus a `PhantomData<fn() -> T>` with no
// borrow, a `SmolStr` is `'static` and owns its bytes, and every other part of
// an answer is a flag, owned data or an interned handle (`TypeId`,
// `FunctionLoc`). Neither conditional pattern evaluation nor inference enters
// here.
#[salsa::tracked(lru = 1024, returns(clone), unsafe(non_salsa_values))]
fn scope_answers<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    scope: ScopeIdx<'db>,
    mode: Mode,
) -> Arc<Answers<'db>> {
    let uses = body_uses(db, func);
    let Some(names) = uses.get(&scope) else {
        return Arc::default();
    };
    let Some(file) = db.lookup_file(func.file(db)) else {
        return Arc::default();
    };
    let body = vlie_hir_queries::function_body(db, func);
    let imports = file_import_map(db, file);
    let lookup = Lookup {
        db,
        func,
        body: &body,
        scope,
        imports: &imports,
        mode,
        accepts: None,
        default_imports: true,
    };
    Arc::new(
        names
            .iter()
            .map(|name| (name.clone(), lookup.prepare(name)))
            .collect(),
    )
}

pub(super) struct Lookup<'a, 'db> {
    pub(super) db: &'db dyn Db,
    pub(super) func: FunctionLoc<'db>,
    pub(super) body: &'a BodyWithSourceMap<'db>,
    pub(super) scope: ScopeIdx<'db>,
    pub(super) imports: &'a FileImportMap<'db>,
    pub(super) mode: Mode,
    /// What the use can take of a layer's declarations. A layer with none
    /// left hides nothing in the layers around it.
    pub(super) accepts: Option<Accepts<'a, 'db>>,
    /// Whether a Kotlin file's default imports are a scope of the lookup.
    pub(super) default_imports: bool,
}

impl<'db> Lookup<'_, 'db> {
    pub(super) fn resolve(&self, name: &str, facts: &dyn ResolutionFacts<'db>) -> Names<'db> {
        self.resolve_at(name, None, facts)
    }

    /// Resolve a use with a source position that can introduce additional
    /// lexical classifier scopes in a Kotlin object's superclass arguments.
    pub(super) fn resolve_at(
        &self,
        name: &str,
        at: Option<rowan::TextSize>,
        facts: &dyn ResolutionFacts<'db>,
    ) -> Names<'db> {
        let db = self.db;
        let _span =
            vlie_runtime::phase_spans::enter(vlie_runtime::counters::AnalysisPhase::Resolution);
        crate::counters::NAMES_RESOLVED.incr();
        // Constant evaluation and temporary scope views may supply their
        // own arenas. A numeric scope alone cannot identify its owner.
        let cached = (self.accepts.is_none() && self.default_imports)
            .then(|| db.lookup_file(self.func.file(db)))
            .flatten()
            .filter(|&file| {
                std::ptr::eq(self.imports, file_import_map(db, file).as_ref())
                    && std::ptr::eq(
                        self.body,
                        vlie_hir_queries::function_body(db, self.func).as_ref(),
                    )
            })
            .and_then(|_| {
                scope_answers(db, self.func, self.scope, self.mode)
                    .get(name)
                    .cloned()
            });
        // Synthesized names need not occur in the HIR.
        let (conditional, names) = match cached.unwrap_or_else(|| self.prepare(name)) {
            Answer::Local(binding) => return smallvec![ResolvedName::Local(binding)],
            Answer::Outer { conditional, names } => (conditional, names),
        };
        if conditional {
            let site = super::UseSite {
                imports: self.imports,
                func: self.func,
                body: self.body,
                scope: self.scope,
            };
            let locals =
                walk_scope_tower_locals(db, &site, name, facts, &|local| self.takes(local));
            if !locals.is_empty() {
                return locals;
            }
        }
        if self.imports.language.is_kotlin()
            && !matches!(self.mode, Mode::ExtensionProperty(_))
            && self.mode.namespace() != Namespace::Type
        {
            let captured = self.captured(name);
            if !captured.is_empty() {
                return captured;
            }
        }
        if self.mode == Mode::KotlinCallee(Namespace::Both)
            && let Some(at) = at
        {
            for (_, class) in super::kotlin_supertype_argument_classifiers(
                db,
                self.imports,
                self.func,
                &self.body.body,
                name,
                at,
            ) {
                let candidate = ResolvedName::Type(class);
                if self.takes(&candidate) {
                    return smallvec![candidate];
                }
            }
        }
        let inner =
            anonymous_class_scope(db, self.imports, self.func, name, self.mode, facts, &|c| {
                self.keep(shared::filter_ns(c, self.mode.namespace()))
            });
        if inner.is_empty() { names } else { inner }
    }

    /// The nearest local `name` of the bodies around the local or anonymous
    /// class this body belongs to. Kotlin asks every local declaration around
    /// a use before the members of any class, so a parameter `size` hides a
    /// property `size` of the object an expression in it creates.
    fn captured(&self, name: &str) -> Names<'db> {
        let mut inner = self.func;
        let mut visited = FxHashSet::default();
        while visited.insert(inner)
            && let Some(site) = capture_site(self.db, inner)
        {
            let owner = site.owner;
            if let Mode::KotlinCallee(ns) = self.mode {
                let at = match site.class {
                    vlie_hir_queries::InnerClass::Local(index) => {
                        vlie_hir_queries::body_sites(self.db, owner)
                            .local_class_scope_in_body(index as usize)
                            .map(|scope| scope.declared_in_body().start())
                    }
                    vlie_hir_queries::InnerClass::Anonymous(index) => site
                        .body
                        .body
                        .anonymous_classes
                        .get(index as usize)
                        .and_then(|info| info.declaration_site.as_ref())
                        .map(|ptr| ptr.start_in_body()),
                };
                let found = kotlin_call_locals(
                    self.db,
                    &super::UseSite {
                        imports: self.imports,
                        func: owner,
                        body: &site.body,
                        scope: site.scope,
                    },
                    name,
                    at,
                    ns,
                    true,
                    &|name| self.takes(name),
                );
                if !found.is_empty() {
                    return found;
                }
            } else {
                let found = self.keep(
                    site.body
                        .scopes
                        .bindings_named(site.scope, name)
                        .map(|(_, binding)| ResolvedName::Captured { owner, binding })
                        .collect(),
                );
                if let Some(nearest) = found.into_iter().next() {
                    return smallvec![nearest];
                }
            }
            inner = owner;
        }
        Names::new()
    }

    /// Whether the lookup's caller takes `candidate`, or asked for any.
    fn takes(&self, candidate: &ResolvedName<'db>) -> bool {
        (!self.mode.reads_variables() || !self.is_local_function(candidate))
            && self.accepts.is_none_or(|accepts| accepts(candidate))
    }

    /// Whether `candidate` is a function declared in a body, this one or
    /// the one it is captured from.
    fn is_local_function(&self, candidate: &ResolvedName<'db>) -> bool {
        match *candidate {
            ResolvedName::Local(binding) => self.body.scopes.is_local_function(binding),
            ResolvedName::Captured { owner, binding } => {
                vlie_hir_queries::function_body(self.db, owner)
                    .scopes
                    .is_local_function(binding)
            }
            _ => false,
        }
    }

    // JLS 6.5.7.1 separates method lookup from variables at every layer.
    fn keep(&self, mut candidates: Names<'db>) -> Names<'db> {
        if self.imports.language.is_kotlin() {
            let extensions = matches!(self.mode, Mode::ExtensionProperty(_));
            let use_site = self.mode.api_use_site();
            candidates.retain(|candidate| {
                super::is_kotlin_callable_available_at(
                    self.db,
                    candidate,
                    self.imports.file,
                    use_site,
                ) && shared::is_extension_property(self.db, self.imports.file, candidate)
                    == extensions
            });
        }
        candidates.retain(|candidate| self.takes(candidate));
        // A matching Kotlin read supplies its own declaration filter,
        // including Java methods that represent Kotlin properties.
        if self.mode.reads_variables() && self.accepts.is_none() {
            shared::without_functions(self.db, self.imports.file, candidates)
        } else if self.mode == Mode::JavaCallee {
            shared::filter_callable(self.db, self.imports.file, candidates)
        } else if self.mode.namespace() != Namespace::Type
            && self.imports.language == Language::Java
        {
            shared::filter_variables(self.db, self.imports.file, candidates)
        } else {
            candidates
        }
    }

    fn prepare(&self, name: &str) -> Answer<'db> {
        let ns = self.mode.namespace();
        let scopes = &self.body.scopes;
        let mut conditional = false;
        if ns != Namespace::Type
            && !matches!(
                self.mode,
                Mode::JavaCallee | Mode::ExtensionProperty(_) | Mode::KotlinCallee(_)
            )
            && let Some((declaring, binding)) = scopes
                .bindings_named(self.scope, name)
                .find(|(_, binding)| self.takes(&ResolvedName::Local(*binding)))
        {
            if scopes
                .get(declaring)
                .is_none_or(|scope| scope.introduced_by.is_none())
            {
                return Answer::Local(binding);
            }
            conditional = true;
        }
        Answer::Outer {
            conditional,
            names: self.outer(name),
        }
    }

    fn outer(&self, name: &str) -> Names<'db> {
        crate::counters::NONLOCAL_LOOKUPS.incr();
        let db = self.db;
        let ns = self.mode.namespace();
        let access = self.mode.check_access();
        if self.imports.language != Language::Java && ns != Namespace::Type {
            let found = walk_extension_receivers(
                db,
                &super::UseSite {
                    imports: self.imports,
                    func: self.func,
                    body: self.body,
                    scope: self.scope,
                },
                name,
                access,
                &|found| self.keep(shared::filter_ns(found, ns)),
            );
            if !found.is_empty() {
                return found;
            }
        }
        let members = members_of_enclosing(
            db,
            &enclosing_type_ids(db, self.func),
            &MembersAsked {
                from_file: self.func.file(db),
                from_package: &shared::package_to_string(&self.imports.package),
                name,
                ns,
                enforce_visibility: access,
                calls: self.mode == Mode::KotlinCallee(Namespace::Both),
                keep: &|c| self.keep(shared::filter_ns(c, ns)),
            },
        );
        if !members.reached.is_empty() {
            return members.reached;
        }
        let asks = super::ImportLookup {
            ns,
            enforce_visibility: access,
            default_imports: self.default_imports,
            use_site: self.mode.api_use_site(),
        };
        let file_level =
            resolve_name_via_import_map(db, self.imports, self.func.file(db), name, asks, &|c| {
                self.keep(c)
            });
        if file_level.is_empty() {
            members.unheld
        } else {
            file_level
        }
    }
}
