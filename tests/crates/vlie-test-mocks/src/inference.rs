// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory substitutes for the expression-walk port.

use std::cell::Cell;

use vlie_hir_queries::{ExprId, FunctionLoc, InnerClass, ParameterlessLambda};
use vlie_inference_context::walk_query_hooks::ResolveHooksProvider;
use vlie_inference_context::{ExprWalk, InferenceContext, state::CallCandidates};
use vlie_inference_flow_facts::NarrowingVec;
use vlie_item_tree::TypeRef;
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

/// Returns the expression types seeded by a test, with no traversal.
/// Calls requiring worklist behavior fail unless a test specifies that behavior.
#[derive(Copy, Clone)]
pub struct InferenceWalk;

type PostCall = for<'db> fn(&mut InferenceContext<'db>, ExprId<'db>);
type Narrowings =
    for<'db> fn(&InferenceContext<'db>, ExprId<'db>) -> (NarrowingVec<'db>, NarrowingVec<'db>);

thread_local! {
    static POST_CALL: Cell<Option<PostCall>> = const { Cell::new(None) };
    static NARROWINGS: Cell<Option<Narrowings>> = const { Cell::new(None) };
}

struct RestorePostCall(Option<PostCall>);

impl Drop for RestorePostCall {
    fn drop(&mut self) {
        POST_CALL.set(self.0);
    }
}

struct RestoreNarrowings(Option<Narrowings>);

impl Drop for RestoreNarrowings {
    fn drop(&mut self) {
        NARROWINGS.set(self.0);
    }
}

impl InferenceWalk {
    /// Execute `check` with a scripted call-attribution response on this thread.
    /// The script is scoped to the check and restored even on unwinding.
    pub fn with_post_call_args<R>(
        script: for<'db> fn(&mut InferenceContext<'db>, ExprId<'db>),
        check: impl FnOnce() -> R,
    ) -> R {
        let _restore = RestorePostCall(POST_CALL.replace(Some(script)));
        check()
    }

    /// Supply condition-outcome facts during a scoped check on this thread.
    pub fn with_narrowings_of<R>(
        script: for<'db> fn(
            &InferenceContext<'db>,
            ExprId<'db>,
        ) -> (NarrowingVec<'db>, NarrowingVec<'db>),
        check: impl FnOnce() -> R,
    ) -> R {
        let _restore = RestoreNarrowings(NARROWINGS.replace(Some(script)));
        check()
    }
}

impl<'db> ExprWalk<'db> for InferenceWalk {
    fn infer_expr(ctx: &mut InferenceContext<'db>, root: ExprId<'db>) -> InferTy<'db> {
        ctx.expr_ty(root)
    }

    fn walk_body(_: &mut InferenceContext<'db>) {
        panic!("unexpected body walk")
    }

    fn retype_poly_argument_in_place(
        _: &mut InferenceContext<'db>,
        _: ExprId<'db>,
        _: Type<'db>,
    ) -> Option<Type<'db>> {
        panic!("unexpected argument reattribution")
    }

    fn post_call_args(ctx: &mut InferenceContext<'db>, expr: ExprId<'db>) {
        let script = POST_CALL.get().expect("unexpected call completion");
        script(ctx, expr);
    }

    fn infer_operator_call(
        _: &mut InferenceContext<'db>,
        _: ExprId<'db>,
        _: ExprId<'db>,
        _: ConventionName,
        _: &[ExprId<'db>],
    ) -> Option<InferTy<'db>> {
        panic!("unexpected operator attribution")
    }

    fn infer_kotlin_callable_ref(
        _: &mut InferenceContext<'db>,
        _: ExprId<'db>,
        _: Option<ExprId<'db>>,
        _: Option<&TypeRef>,
        _: &str,
    ) -> InferTy<'db> {
        panic!("unexpected callable reference attribution")
    }

    fn record_implicit_it_at_class(
        _: &mut InferenceContext<'db>,
        _: InnerClass,
    ) -> Option<ParameterlessLambda<'db>> {
        panic!("unexpected implicit parameter recording")
    }

    fn most_specific_extension_property(
        _: &InferenceContext<'db>,
        names: &[ResolvedName<'db>],
        _: Option<Type<'db>>,
        _: Type<'db>,
    ) -> Option<ResolvedName<'db>> {
        match names {
            [] => None,
            [name] => Some(name.clone()),
            _ => panic!("unexpected competing extension properties"),
        }
    }

    fn operator_callback_candidates(
        _: &InferenceContext<'db>,
        _: ExprId<'db>,
        _: &str,
        _: &[ExprId<'db>],
        _: ExprId<'db>,
        _: &InferTy<'db>,
    ) -> CallCandidates<'db> {
        panic!("unexpected operator callback selection")
    }

    fn narrowings_of(
        ctx: &InferenceContext<'db>,
        expr: ExprId<'db>,
    ) -> (NarrowingVec<'db>, NarrowingVec<'db>) {
        NARROWINGS.get().map_or_else(
            || (NarrowingVec::new(), NarrowingVec::new()),
            |script| script(ctx, expr),
        )
    }
}

/// The real lower-level type and place lookup used with an isolated walk.
/// Each companion registers this value in its own test binary, avoiding
/// competing providers when the full production body walker is linked.
pub const RESOLVE_HOOKS: ResolveHooksProvider = ResolveHooksProvider {
    resolve_type_ref_in_body_scope: vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope,
    kotlin_member_hidden: vlie_inference_member_attribution::member_access_and_type_resolution::kotlin_member_hidden,
    resolve_narrow_target: |ctx, expr| vlie_inference_contract_attribution_kotlin::narrow_places::resolve_narrow_target::<InferenceWalk>(ctx, expr),
};

/// Construct an inference context for a declared member from in-memory HIR.
pub fn context_for_function<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    func: FunctionLoc<'db>,
) -> InferenceContext<'db> {
    InferenceContext::new(
        db,
        func,
        vlie_hir_queries::function_body(db, func),
        vlie_name_resolution::import_map::file_import_map(db, sf),
    )
}

/// Construct an inference context for the first member of a top-level item.
pub fn context<'db>(db: &'db dyn Db, sf: SourceFile, item: u32) -> InferenceContext<'db> {
    let func = FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(item),
        0,
    );
    context_for_function(db, sf, func)
}

/// Construct a non-parameterized nominal type with the written nullability.
pub fn nominal<'db>(db: &'db dyn Db, base: TypeId<'db>, nullability: Nullability) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            outer: None,
            args: Box::new([]),
        },
        nullability,
    )
}

/// Construct a function type for an attributed callback input.
pub fn function_type<'db>(
    db: &'db dyn Db,
    receiver: Option<Type<'db>>,
    params: &[Type<'db>],
    ret: Type<'db>,
    suspend: bool,
    nullability: Nullability,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Function {
            receiver,
            params: params.into(),
            ret,
            suspend,
        },
        nullability,
    )
}

/// Construct a context over a test database's body without running the walk.
pub fn body_context<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> InferenceContext<'db> {
    let file = db.lookup_file(func.file(db)).expect("test file exists");
    context_for_function(db, file, func)
}

type InferExpr = for<'db> fn(&mut InferenceContext<'db>, ExprId<'db>) -> InferTy<'db>;
type WalkBody = for<'db> fn(&mut InferenceContext<'db>);
type RetypeArgument =
    for<'db> fn(&mut InferenceContext<'db>, ExprId<'db>, Type<'db>) -> Option<Type<'db>>;
type OperatorCall = for<'db> fn(
    &mut InferenceContext<'db>,
    ExprId<'db>,
    ExprId<'db>,
    ConventionName,
    &[ExprId<'db>],
) -> Option<InferTy<'db>>;
type CallableReference = for<'db> fn(
    &mut InferenceContext<'db>,
    ExprId<'db>,
    Option<ExprId<'db>>,
    Option<&TypeRef>,
    &str,
) -> InferTy<'db>;
type ImplicitParameter =
    for<'db> fn(&mut InferenceContext<'db>, InnerClass) -> Option<ParameterlessLambda<'db>>;
type ExtensionProperty = for<'db> fn(
    &InferenceContext<'db>,
    &[ResolvedName<'db>],
    Option<Type<'db>>,
    Type<'db>,
) -> Option<ResolvedName<'db>>;
type OperatorCandidates = for<'db> fn(
    &InferenceContext<'db>,
    ExprId<'db>,
    &str,
    &[ExprId<'db>],
    ExprId<'db>,
    &InferTy<'db>,
) -> CallCandidates<'db>;

/// Responses at the walk port. A response receives the caller's context,
/// so it can return an interned value constructed in the correct database
/// and record the facts the caller is entitled to read. A missing response
/// fails immediately if the operation is called, except `infer_expr`, which
/// reads pre-attributed types by default.
#[derive(Clone, Copy, Default)]
pub struct WalkScript {
    /// Type the requested expression.
    pub infer_expr: Option<InferExpr>,
    /// Attribute the requested child body.
    pub walk_body: Option<WalkBody>,
    /// Re-attribute an argument against a target type.
    pub retype_argument: Option<RetypeArgument>,
    /// Record the selected call and its type.
    pub complete_call: Option<PostCall>,
    /// Resolve an operator convention.
    pub operator_call: Option<OperatorCall>,
    /// Attribute a callable reference.
    pub callable_reference: Option<CallableReference>,
    /// Record an implicit parameter at a class declaration.
    pub implicit_parameter: Option<ImplicitParameter>,
    /// Select an extension property.
    pub extension_property: Option<ExtensionProperty>,
    /// Collect applicable operator candidates.
    pub operator_candidates: Option<OperatorCandidates>,
    /// Supply flow facts at a condition.
    pub narrowings: Option<Narrowings>,
}

thread_local! {
    static SCRIPT: Cell<WalkScript> = Cell::new(WalkScript::default());
}

/// Run a test with explicit responses to walk operations. Scripts are scoped
/// to the calling thread and restored on unwind; no Salsa handles escape
/// their database lifetime. Nested scopes restore the outer script.
pub fn with_walk_script<T>(script: WalkScript, run: impl FnOnce() -> T) -> T {
    struct Restore(WalkScript);
    impl Drop for Restore {
        fn drop(&mut self) {
            SCRIPT.set(self.0);
        }
    }
    let _restore = Restore(SCRIPT.replace(script));
    run()
}

/// Reads expression types supplied by the test and delegates other walk
/// operations to the responses installed by [`with_walk_script`].
#[derive(Clone, Copy)]
pub struct PretypedWalk;

impl<'db> ExprWalk<'db> for PretypedWalk {
    fn infer_expr(ctx: &mut InferenceContext<'db>, root: ExprId<'db>) -> InferTy<'db> {
        if let Some(respond) = SCRIPT.get().infer_expr {
            return respond(ctx, root);
        }
        ctx.in_progress
            .expr_tys
            .get(root)
            .expect("test supplies expression type")
            .clone()
    }

    fn walk_body(ctx: &mut InferenceContext<'db>) {
        SCRIPT
            .get()
            .walk_body
            .expect("test supplies body attribution")(ctx);
    }

    fn retype_poly_argument_in_place(
        ctx: &mut InferenceContext<'db>,
        arg: ExprId<'db>,
        target: Type<'db>,
    ) -> Option<Type<'db>> {
        SCRIPT
            .get()
            .retype_argument
            .expect("test supplies poly argument attribution")(ctx, arg, target)
    }

    fn post_call_args(ctx: &mut InferenceContext<'db>, expr: ExprId<'db>) {
        SCRIPT
            .get()
            .complete_call
            .expect("test supplies call completion")(ctx, expr);
    }

    fn infer_operator_call(
        ctx: &mut InferenceContext<'db>,
        expr: ExprId<'db>,
        receiver: ExprId<'db>,
        convention: ConventionName,
        args: &[ExprId<'db>],
    ) -> Option<InferTy<'db>> {
        SCRIPT
            .get()
            .operator_call
            .expect("test supplies operator attribution")(
            ctx, expr, receiver, convention, args
        )
    }

    fn infer_kotlin_callable_ref(
        ctx: &mut InferenceContext<'db>,
        expr: ExprId<'db>,
        receiver: Option<ExprId<'db>>,
        type_ref: Option<&TypeRef>,
        name: &str,
    ) -> InferTy<'db> {
        SCRIPT
            .get()
            .callable_reference
            .expect("test supplies callable reference attribution")(
            ctx, expr, receiver, type_ref, name,
        )
    }

    fn record_implicit_it_at_class(
        ctx: &mut InferenceContext<'db>,
        class: InnerClass,
    ) -> Option<ParameterlessLambda<'db>> {
        SCRIPT
            .get()
            .implicit_parameter
            .expect("test supplies implicit parameter recording")(ctx, class)
    }

    fn most_specific_extension_property(
        ctx: &InferenceContext<'db>,
        names: &[ResolvedName<'db>],
        dispatch: Option<Type<'db>>,
        receiver: Type<'db>,
    ) -> Option<ResolvedName<'db>> {
        SCRIPT
            .get()
            .extension_property
            .expect("test supplies extension property selection")(
            ctx, names, dispatch, receiver
        )
    }

    fn operator_callback_candidates(
        ctx: &InferenceContext<'db>,
        expr: ExprId<'db>,
        name: &str,
        args: &[ExprId<'db>],
        operand: ExprId<'db>,
        receiver: &InferTy<'db>,
    ) -> CallCandidates<'db> {
        SCRIPT
            .get()
            .operator_candidates
            .expect("test supplies operator callback candidates")(
            ctx, expr, name, args, operand, receiver,
        )
    }

    fn narrowings_of(
        ctx: &InferenceContext<'db>,
        condition: ExprId<'db>,
    ) -> (NarrowingVec<'db>, NarrowingVec<'db>) {
        SCRIPT
            .get()
            .narrowings
            .expect("test supplies flow narrowing")(ctx, condition)
    }
}
