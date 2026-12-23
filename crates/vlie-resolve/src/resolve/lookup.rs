// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Simple names used in a scope, including negative answers. A body with
//! many nested declarations pays for the uses in each scope only. Copying
//! the whole visible environment at each declaration would be quadratic.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::{SmallVec, smallvec};
use smol_str::SmolStr;
use vlie_hir::{BodyWithSourceMap, Expr, FunctionLoc, ScopeIdx};
use vlie_salsa::{Db, Language};

use crate::import_map::{FileImportMap, file_import_map};
use crate::types::{Namespace, ResolvedName};

use super::{
    InnerClassSupertypes, anonymous_class_scope, enclosing_class_members,
    resolve_name_via_import_map, shared, walk_implicit_receivers, walk_scope_tower_locals,
};

type Names<'db> = SmallVec<[ResolvedName<'db>; 1]>;
type Uses<'db> = FxHashMap<ScopeIdx<'db>, FxHashSet<SmolStr>>;
type Answers<'db> = FxHashMap<SmolStr, Answer<'db>>;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Mode {
    Visible(Namespace),
    Any(Namespace),
    /// Only the functions, methods and constructors of the name, at every
    /// layer: a variable neither answers nor ends the walk.
    Callable,
    /// What a Kotlin call on an explicit receiver can mean: a source member
    /// that takes no receiver neither answers nor ends the walk.
    KotlinExtension,
}

impl Mode {
    fn namespace(self) -> Namespace {
        match self {
            Self::Visible(ns) | Self::Any(ns) => ns,
            Self::Callable | Self::KotlinExtension => Namespace::Value,
        }
    }

    fn check_access(self) -> bool {
        !matches!(self, Self::Any(_))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Answer<'db> {
    Local(vlie_hir::BindingId<'db>),
    /// A conditional local is judged at the use. Caller-supplied inner
    /// supertypes also take precedence over these reusable layers.
    Outer {
        conditional: bool,
        names: Names<'db>,
    },
}

pub(super) fn set_memo_capacity(db: &mut dyn Db, budget: vlie_common::MemoBudget) {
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
    let body = vlie_hir::function_body(db, func);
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
    let body = vlie_hir::function_body(db, func);
    let imports = file_import_map(db, file);
    let lookup = Lookup {
        db,
        func,
        body: &body,
        scope,
        imports: &imports,
        mode,
        accepts: None,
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
    /// A test of the caller's own each candidate must pass, besides those of
    /// `mode`. The answers one gives aren't cached.
    pub(super) accepts: Option<&'a dyn Fn(&ResolvedName<'db>) -> bool>,
}

impl<'db> Lookup<'_, 'db> {
    pub(super) fn resolve(
        &self,
        name: &str,
        supertypes: &dyn InnerClassSupertypes<'db>,
    ) -> Names<'db> {
        let db = self.db;
        let _span =
            vlie_common::phase_spans::enter(vlie_common::counters::AnalysisPhase::Resolution);
        crate::counters::NAMES_RESOLVED.incr();
        // Constant evaluation and temporary scope views may supply their
        // own arenas. A numeric scope alone cannot identify its owner.
        let cached = db
            .lookup_file(self.func.file(db))
            .filter(|_| self.accepts.is_none())
            .filter(|&file| {
                std::ptr::eq(self.imports, file_import_map(db, file).as_ref())
                    && std::ptr::eq(self.body, vlie_hir::function_body(db, self.func).as_ref())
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
            let mut locals =
                walk_scope_tower_locals(db, self.imports, self.func, self.body, self.scope, name);
            locals.retain(|local| self.accepts(local));
            if !locals.is_empty() {
                return locals;
            }
        }
        let inner = anonymous_class_scope(
            db,
            self.imports,
            self.func,
            name,
            self.mode.check_access(),
            supertypes,
            &|c| self.keep(shared::filter_ns(c, self.mode.namespace())),
        );
        if inner.is_empty() { names } else { inner }
    }

    fn accepts(&self, candidate: &ResolvedName<'db>) -> bool {
        self.accepts.is_none_or(|accepts| accepts(candidate))
    }

    // JLS 6.5.7.1 separates method lookup from variables at every layer.
    fn keep(&self, mut candidates: Names<'db>) -> Names<'db> {
        candidates.retain(|candidate| self.accepts(candidate));
        if self.mode == Mode::Callable {
            shared::filter_callable(self.db, self.imports.file, candidates)
        } else if self.mode == Mode::KotlinExtension {
            shared::filter_receiver_takers(self.db, self.imports.file, candidates)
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
            && self.mode != Mode::Callable
            && let Some((declaring, binding)) = scopes
                .bindings_named(self.scope, name)
                .find(|(_, binding)| self.accepts(&ResolvedName::Local(*binding)))
        {
            if scopes.scopes[declaring].introduced_by.is_none() {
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
            let found = walk_implicit_receivers(
                db,
                self.imports,
                self.func,
                self.body,
                self.scope,
                name,
                access,
            );
            let found = self.keep(shared::filter_ns(found, ns));
            if !found.is_empty() {
                return found;
            }
        }
        let companions = self.imports.language != Language::Java;
        let members = enclosing_class_members(db, self.func, name, access, companions, &|c| {
            self.keep(shared::filter_ns(c, ns))
        });
        if !members.is_empty() {
            return members;
        }
        resolve_name_via_import_map(
            db,
            self.imports,
            self.func.file(db),
            name,
            ns,
            access,
            &|c| self.keep(c),
        )
    }
}
