// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The calls of a declaration.

use starlark::environment::MethodsBuilder;
use starlark::eval::Evaluator;
use starlark::starlark_module;
use starlark::values::Value;
use starlark::values::structs::AllocStruct;
use vlie_def::ClassViewKey;
use vlie_salsa::VlieDatabase;
use vlie_service::{DefKind, Destination, ReferenceKind};

use super::{Callers, DeclarationValue, optional};
use crate::api::Me;
use crate::key::Key;
use crate::paged::{Limit, sorted_page};
use crate::place::Place;
use crate::run::refuse;

/// The word a script reads for how a reference uses its symbol.
fn reference_kind(kind: ReferenceKind) -> &'static str {
    match kind {
        ReferenceKind::Read => "read",
        ReferenceKind::Write => "write",
        ReferenceKind::Import => "import",
        ReferenceKind::TypeRef => "type",
        ReferenceKind::Operator => "operator",
        ReferenceKind::Declaration => "declaration",
    }
}

#[starlark_module]
pub(crate) fn declaration_methods(builder: &mut MethodsBuilder) {
    /// Its references, without the declaration itself.
    fn refs<'v>(
        this: Me<'v, DeclarationValue>,
        #[starlark(require = named, default = 1000)] limit: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let limit = Limit::new(limit)?;
        this.run.enter("declaration.refs", eval)?;
        this.ensure_fresh()?;
        let run = &this.run;
        let page = run.read(|db| {
            let references = this
                .key
                .symbol(db)
                .map(|symbol| vlie_service::find_references(db, &symbol, false))
                .unwrap_or_default();
            let places = references
                .into_iter()
                .filter_map(|reference| {
                    let file = db.lookup_file(reference.file)?;
                    let place = Place::in_file(run, db, file, reference.range);
                    Some((place, reference_kind(reference.kind)))
                })
                .collect();
            sorted_page(places, limit, Clone::clone)
        })?;
        let heap = eval.heap();
        Ok(page.alloc(run, heap, |(place, kind)| {
            heap.alloc(AllocStruct([
                ("location", place.alloc(heap)),
                ("kind", heap.alloc(kind)),
            ]))
        }))
    }

    /// The types that extend it, or the members that override it.
    fn impls<'v>(
        this: Me<'v, DeclarationValue>,
        #[starlark(require = named, default = 1000)] limit: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        this.related("declaration.impls", limit, eval, |db, symbol| {
            vlie_service::implementations(db, ClassViewKey::POOL, symbol)
                .iter()
                .filter_map(|target| Key::at(db, target))
                .collect()
        })
    }

    /// The declarations that call it, with the call sites.
    fn callers<'v>(
        this: Me<'v, DeclarationValue>,
        #[starlark(require = named, default = 1000)] limit: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        this.calls(
            "declaration.callers",
            limit,
            eval,
            vlie_service::incoming_calls,
            Callers::Ends,
        )
    }

    /// The declarations it calls, with the call sites.
    fn callees<'v>(
        this: Me<'v, DeclarationValue>,
        #[starlark(require = named, default = 1000)] limit: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        this.calls(
            "declaration.callees",
            limit,
            eval,
            vlie_service::outgoing_calls,
            Callers::Declaration,
        )
    }

    /// Its direct supertypes.
    fn supertypes<'v>(
        this: Me<'v, DeclarationValue>,
        #[starlark(require = named, default = 1000)] limit: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        this.require_type("supertypes")?;
        this.related("declaration.supertypes", limit, eval, |db, symbol| {
            types(db, symbol, vlie_service::supertypes)
        })
    }

    /// Its direct subtypes.
    fn subtypes<'v>(
        this: Me<'v, DeclarationValue>,
        #[starlark(require = named, default = 1000)] limit: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        this.require_type("subtypes")?;
        this.related("declaration.subtypes", limit, eval, |db, symbol| {
            types(db, symbol, vlie_service::subtypes)
        })
    }

    /// The editor's hover text for its name.
    fn hover<'v>(
        this: Me<'v, DeclarationValue>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        this.run.enter("declaration.hover", eval)?;
        this.ensure_fresh()?;
        let hover = this.run.read(|db| {
            // A name in a header has the hover of its own place.
            let place = this
                .key
                .destination(db)
                .or_else(|| vlie_service::destination(db, None, &this.key.symbol(db)?));
            match place? {
                Destination::Workspace(target) => {
                    let file = db.lookup_file(target.file)?;
                    vlie_service::hover(db, file, target.focus_range.start())
                }
                Destination::Library(library) => vlie_service::library::library_hover(
                    db,
                    &library.document,
                    library.focus_range.start(),
                ),
            }
        })?;
        let heap = eval.heap();
        Ok(optional(hover, |hover| heap.alloc(hover.markdown)))
    }
}

/// The types `related` gives for the type `symbol`.
fn types<'db>(
    db: &'db VlieDatabase,
    symbol: &DefKind<'db>,
    related: impl FnOnce(
        &'db dyn vlie_salsa::Db,
        vlie_salsa::TypeId<'db>,
    ) -> Vec<vlie_salsa::TypeId<'db>>,
) -> Vec<Key> {
    let DefKind::Type(tid) = symbol else {
        return Vec::new();
    };
    related(db, *tid)
        .into_iter()
        .filter_map(|tid| Key::of(db, &DefKind::Type(tid)))
        .collect()
}

impl DeclarationValue {
    pub(super) fn require_type(&self, call: &str) -> starlark::Result<()> {
        self.ensure_fresh()?;
        let is_type = match self.key {
            // An annotation and an import name a type.
            Key::Part { .. } => self
                .run
                .read(|db| matches!(self.key.symbol(db), Some(DefKind::Type(_))))?,
            _ => self.key.is_type(),
        };
        if is_type {
            return Ok(());
        }
        let described = self.described()?;
        Err(refuse(format!(
            "`{call}` needs a type, and `{}` is a {}",
            described.name, described.kind
        )))
    }
}
