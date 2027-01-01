// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The calls of a declaration.

use starlark::environment::MethodsBuilder;
use starlark::eval::Evaluator;
use starlark::starlark_module;
use starlark::values::Value;
use starlark::values::structs::AllocStruct;
use vlie_declaration_index::ClassViewKey;
use vlie_salsa::VlieDatabase;
use {
    vlie_hir_queries::DefKind,
    vlie_ide_symbol_queries::{Destination, ReferenceKind},
};

use super::{Callers, DeclarationValue, optional};
use crate::api::Me;
use crate::key::Key;
use crate::paged::{Limit, sorted_page};
use crate::place::Place;
use vlie_script_execution::run::refuse;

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
pub fn declaration_methods(builder: &mut MethodsBuilder) {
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
                .map(|symbol| vlie_ide_symbol_queries::find_references(db, &symbol, false))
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
            vlie_ide_symbol_queries::implementations(db, ClassViewKey::POOL, symbol)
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
            vlie_ide_navigation_targets::navigation_ext::incoming_calls,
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
            vlie_ide_navigation_targets::navigation_ext::outgoing_calls,
            Callers::Declaration,
        )
    }

    /// Its direct supertypes.
    fn supertypes<'v>(
        this: Me<'v, DeclarationValue>,
        #[starlark(require = named, default = 1000)] limit: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        this.related_types(
            "declaration.supertypes",
            "supertypes",
            limit,
            eval,
            vlie_ide_symbol_queries::supertypes,
        )
    }

    /// Its direct subtypes.
    fn subtypes<'v>(
        this: Me<'v, DeclarationValue>,
        #[starlark(require = named, default = 1000)] limit: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        this.related_types(
            "declaration.subtypes",
            "subtypes",
            limit,
            eval,
            vlie_ide_symbol_queries::subtypes,
        )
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
            let place = this.key.destination(db).or_else(|| {
                vlie_ide_declaration_rendering::library::destination(
                    db,
                    None,
                    &this.key.symbol(db)?,
                )
            });
            match place? {
                Destination::Workspace(target) => {
                    let file = db.lookup_file(target.file)?;
                    vlie_ide_declaration_rendering::hover(db, file, target.focus_range.start())
                }
                Destination::Library(library) => {
                    vlie_ide_declaration_rendering::library::library_hover(
                        db,
                        &library.document,
                        library.focus_range.start(),
                    )
                }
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
    /// Runs `supertypes` or `subtypes` in a single snapshot read (one write
    /// turn on staged state), checking `limit` and freshness before querying.
    fn related_types<'v>(
        &self,
        call: &'static str,
        short_name: &'static str,
        limit: i32,
        eval: &Evaluator<'v, '_, '_>,
        related: impl for<'db> FnOnce(
            &'db dyn vlie_salsa::Db,
            vlie_salsa::TypeId<'db>,
        ) -> Vec<vlie_salsa::TypeId<'db>>,
    ) -> starlark::Result<Value<'v>> {
        let limit = Limit::new(limit)?;
        let run = &self.run;
        run.enter(call, eval)?;
        self.ensure_fresh()?;
        enum Checked {
            Ok(crate::paged::Page<Key>),
            NotAType(Option<(smol_str::SmolStr, &'static str)>),
        }
        let outcome = run.read(|db| {
            let symbol = self.key.symbol(db);
            let is_type = match self.key {
                Key::Part { .. } => matches!(symbol, Some(DefKind::Type(_))),
                _ => self.key.is_type(),
            };
            if !is_type {
                let described = self
                    .described
                    .get()
                    .and_then(|found| found.as_deref().map(|d| (d.name.clone(), d.kind)))
                    .or_else(|| super::describe(&self.key, db).map(|d| (d.name, d.kind)));
                return Checked::NotAType(described);
            }
            let keys = symbol
                .map(|symbol| types(db, &symbol, related))
                .unwrap_or_default();
            Checked::Ok(sorted_page(keys, limit, |key| key.order(run, db)))
        })?;
        match outcome {
            Checked::Ok(page) => {
                let heap = eval.heap();
                Ok(page.alloc(run, heap, |key| heap.alloc(DeclarationValue::new(run, key))))
            }
            Checked::NotAType(Some((name, kind))) => Err(refuse(format!(
                "`{short_name}` needs a type, and `{name}` is a {kind}"
            ))),
            Checked::NotAType(None) => Err(refuse("the declaration has no name")),
        }
    }
}
