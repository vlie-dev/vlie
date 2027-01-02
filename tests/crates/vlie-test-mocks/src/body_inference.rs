// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scripted body-inference port for tests of crates below body attribution.
//!
//! A consumer registers `PROVIDER` in its own test binary. Registration is
//! deliberately explicit because binaries with the real provider must not
//! acquire a second provider through feature unification.

use std::cell::RefCell;
use std::sync::Arc;

use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{BodyOwner, ExprId, FunctionLoc, InferenceResult, InnerStep};
use vlie_inference_interface::body_inference_hooks::BodyInferenceProvider;
use vlie_inference_receiver_lookup::property_declarations::{
    declared_member_function, omitted_property_body,
};
use vlie_salsa::{Db, DeclOrigin, FileId, SourceFile, TypeId};
use vlie_type_model::{Nullability, PrimitiveType, Type};
use vlie_type_views::platform_reading::inferred_type_as_viewed;

/// One scripted result, owned independently of a Salsa database.
#[derive(Copy, Clone, Debug)]
pub enum MockBodyType {
    /// A resolved primitive.
    Primitive(PrimitiveType),
    /// A body that returns Unit or void.
    Unit,
    /// A body that never completes normally.
    Never,
    /// An erroneous inferred body type, with the cycle solver's verdict.
    Error { acyclic: bool },
}

impl MockBodyType {
    fn resolve(self, db: &dyn Db) -> Type<'_> {
        match self {
            Self::Primitive(primitive) => Type::new_primitive(db, primitive),
            Self::Unit => Type::new_unit(db),
            Self::Never => Type::new_never(db, Nullability::NotNull),
            Self::Error { .. } => Type::new_error(db),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BodyKey {
    file: FileId,
    item: Option<ItemLoc>,
    owner: BodyOwner,
    inner: Vec<InnerStep>,
}

impl BodyKey {
    fn of(db: &dyn Db, body: FunctionLoc<'_>) -> Self {
        Self {
            file: body.file(db),
            item: body.item_loc(db).cloned(),
            owner: body.owner(db),
            inner: body.inner(db).to_vec(),
        }
    }
}

type Results = Vec<(BodyKey, MockBodyType)>;

thread_local! {
    static RESULTS: RefCell<Results> = const { RefCell::new(Vec::new()) };
}

struct Restore(Results);

impl Drop for Restore {
    fn drop(&mut self) {
        RESULTS.with(|results| *results.borrow_mut() = std::mem::take(&mut self.0));
    }
}

/// Script results for calls performed by `run` on the calling thread.
/// Bodies absent from the script have no inferred type. The preceding
/// script is restored when `run` returns or unwinds. Use a fresh TestDb
/// for each script when invoking Salsa queries: memoized results do not
/// depend on this thread-local test input.
pub fn with_body_types<'db, R>(
    db: &'db dyn Db,
    results: &[(FunctionLoc<'db>, MockBodyType)],
    run: impl FnOnce() -> R,
) -> R {
    let next = results
        .iter()
        .map(|&(body, result)| (BodyKey::of(db, body), result))
        .collect();
    let _restore = Restore(RESULTS.with(|results| results.replace(next)));
    run()
}

fn scripted_return(db: &dyn Db, body: FunctionLoc<'_>) -> Option<MockBodyType> {
    let key = BodyKey::of(db, body);
    RESULTS.with(|results| {
        results
            .borrow()
            .iter()
            .find_map(|(candidate, ty)| (candidate == &key).then_some(*ty))
    })
}

fn inferred_return<'db>(db: &'db dyn Db, body: FunctionLoc<'db>) -> Option<Type<'db>> {
    scripted_return(db, body).map(|ty| ty.resolve(db))
}

fn missing_anonymous<'db>(_: &'db dyn Db, _: FunctionLoc<'db>, _: u32) -> Option<Type<'db>> {
    None
}

fn omitted_member<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: u32,
    written: &vlie_item_tree::TypeRef,
) -> Option<(FunctionLoc<'db>, Type<'db>)> {
    if !matches!(written, vlie_item_tree::TypeRef::Error) {
        return None;
    }
    let DeclOrigin::Source(file) = owner.origin(db) else {
        return None;
    };
    let file = db.lookup_file(file)?;
    let tree = vlie_declaration_index::declarations_in(db, view, file);
    let loc = vlie_declaration_index::locate_class_path(tree, &owner.fqn(db).class_path)?;
    let body = omitted_property_body(db, view, file, &loc, index)?;
    let ty = inferred_return(db, body)?;
    Some((body, inferred_type_as_viewed(db, view, file, ty)))
}

fn inferred_member<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    file: SourceFile,
    loc: &ItemLoc,
    index: u32,
) -> Option<Type<'db>> {
    let ty = inferred_return(db, declared_member_function(db, view, file, loc, index))?;
    Some(inferred_type_as_viewed(db, view, file, ty))
}

fn empty_inference<'db>(_: &'db dyn Db, _: FunctionLoc<'db>) -> Arc<InferenceResult<'db>> {
    Arc::new(InferenceResult::empty())
}

fn acyclic<'db>(db: &'db dyn Db, body: FunctionLoc<'db>) -> bool {
    match scripted_return(db, body) {
        Some(MockBodyType::Error { acyclic }) => acyclic,
        Some(_) => true,
        None => false,
    }
}

/// Register this provider with `inventory::submit!` in an isolated test
/// binary whose production dependencies do not register body inference.
pub const PROVIDER: BodyInferenceProvider = BodyInferenceProvider {
    anonymous_supertype: missing_anonymous,
    omitted_member_type: omitted_member,
    inferred_member_return_type: inferred_member,
    fn_inferred_return_type: inferred_return,
    property_type_from_body: inferred_return,
    declared_member_function,
    as_viewed: inferred_type_as_viewed,
    inference_cyclic: empty_inference,
    first_stage_inference: empty_inference,
    completed_lexical_ancestor: empty_inference,
    implicit_return_is_acyclic: acyclic,
};

type CallbackScript = Option<(BodyKey, u32, Vec<(DeclOrigin, vlie_salsa::FqName)>)>;

thread_local! {
    static CALLBACK: RefCell<CallbackScript> = const { RefCell::new(None) };
}

struct RestoreCallback(CallbackScript);

impl Drop for RestoreCallback {
    fn drop(&mut self) {
        CALLBACK.with(|callback| *callback.borrow_mut() = self.0.take());
    }
}

/// Script the checked exception classes of one callback in one body.
/// The script owns declaration identities and restores the preceding
/// result on return or unwind.
pub fn with_callback_thrown<'db, R>(
    ctx: &vlie_inference_context::context::InferenceContext<'db>,
    arg: ExprId<'db>,
    thrown: &[TypeId<'db>],
    run: impl FnOnce() -> R,
) -> R {
    let entries = thrown
        .iter()
        .map(|t| (t.origin(ctx.db), t.fqn(ctx.db)))
        .collect();
    let script = (
        BodyKey::of(ctx.db, ctx.func),
        arg.into_raw().into_u32(),
        entries,
    );
    let _restore = RestoreCallback(CALLBACK.with(|callback| callback.replace(Some(script))));
    run()
}

fn scripted_callback_thrown<'db>(
    ctx: &vlie_inference_context::context::InferenceContext<'db>,
    arg: ExprId<'db>,
) -> Option<Vec<Type<'db>>> {
    let body = BodyKey::of(ctx.db, ctx.func);
    let entries = CALLBACK.with(|callback| {
        let callback = callback.borrow();
        let (key, site, entries) = callback.as_ref()?;
        (*key == body && *site == arg.into_raw().into_u32()).then(|| entries.clone())
    })?;
    Some(
        entries
            .into_iter()
            .map(|(origin, name)| {
                Type::new(
                    ctx.db,
                    vlie_type_model::TypeKind::Applied {
                        base: TypeId::new(ctx.db, origin, name),
                        args: Box::new([]),
                        outer: None,
                    },
                    Nullability::NotNull,
                )
            })
            .collect(),
    )
}

/// Checked callback provider for isolated lower-crate tests.
pub const CALLBACK_THROWN_PROVIDER:
    vlie_inference_context::walk_query_hooks::CallbackThrownProvider =
    vlie_inference_context::walk_query_hooks::CallbackThrownProvider {
        callback_thrown: scripted_callback_thrown,
    };

/// Shared descriptor fixture for lower-crate tests. Register explicitly in
/// a binary without the production SAM provider.
pub const SAM_PROVIDER: vlie_inference_context::walk_query_hooks::SamSignatureProvider =
    vlie_inference_context::walk_query_hooks::SamSignatureProvider {
        sam_function_shape: scripted_sam,
    };

fn scripted_sam<'db>(
    ty: Type<'db>,
    ctx: &vlie_inference_context::context::InferenceContext<'db>,
) -> Option<vlie_inference_context::walk_query_hooks::SamFunctionShape<'db>> {
    use vlie_type_model::{TypeArg, TypeKind};
    let TypeKind::Applied { base, args, .. } = ty.kind(ctx.db) else {
        return None;
    };
    let fqn = base.fqn_ref(ctx.db);
    if !fqn.package.is_empty() || fqn.class_path.len() != 1 {
        return None;
    }
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    match (fqn.class_path[0].as_str(), args.as_ref()) {
        ("Action", [TypeArg::Invariant(input), TypeArg::Invariant(result)]) => {
            Some((None, vec![*input], *result, false))
        }
        ("Action", []) => Some((None, vec![], Type::new_unit(ctx.db), false)),
        ("Value", []) => Some((None, vec![], int, false)),
        ("One", []) => Some((None, vec![int], int, false)),
        ("Extension", []) => Some((Some(int), vec![], int, false)),
        ("Two", []) => Some((None, vec![int, int], int, false)),
        ("FixtureSam", []) => Some((
            None,
            vec![ctx.value_type(PrimitiveType::Int)],
            ctx.value_type(PrimitiveType::Long),
            false,
        )),
        _ => None,
    }
}
