// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! HIR data model — Body, Expr, Pat, Stmt arenas, DefId, BodySourceMap.
//!
//! This crate provides the HIR (High-level Intermediate Representation) for
//! Java and Kotlin. It defines the arena-based per-function Body structure,
//! expression/pattern/statement enums, DefId for global definition identity,
//! and the Salsa query signatures for body lowering and type inference.
//!
//! ## Architecture
//!
//! HIR is strictly separated from the Text World (Rowan CST). The lowering
//! process (§3b of the HIR spec) is the only gateway between worlds, and it
//! is a one-way dehydration: CST → HIR.
//!
//! ## Key Types
//!
//! - [`Body`] — Arena-based function body with Expr/Pat/Stmt/Binding/Label arenas
//! - [`DefId`] — Global definition identifier (plain struct, not interned)
//! - [`FunctionLoc`] — Salsa-interned function locator (file + ItemLoc + member index)
//! - [`BodySourceMap`] — Bidirectional CST ↔ HIR mapping
//! - [`InferenceResult`] — Type inference side tables

mod binding;
mod bodies;
mod call_labels;
mod contracts;
pub mod counters;
mod def_id;
mod expr;
mod inference;
mod java_body_class_signature;
mod local_anon_lookup;
mod lower;
mod narrowing;
pub use java_body_class_signature::{
    BodyClassSignaturePlace, BodyClassSignatureType, java_body_class_signatures,
};
pub use local_anon_lookup::{
    anonymous_class_type_id, body_class_type_id, class_type_params, declaring_body,
    inner_class_type_id, inner_member_function, inner_method_member, inner_method_owner_class,
    inner_method_type_params, is_inner_body_class, is_local_or_anonymous, local_class_item,
    local_class_type_id, local_field_type_ref, local_or_anon_declared_methods,
    local_or_anon_member_field, local_or_anon_member_method, local_or_anon_member_type,
    local_or_anon_members, local_or_anon_method_item, local_or_anon_methods,
    method_type_param_owner, method_type_param_owner_in_view,
};
pub use lower::{
    FieldInit, FieldInitBody, JavaFieldInitLowering, anonymous_method_item, declaring_function,
    function_declaration_node, inner_field_item, inner_member_item, inner_method_info,
    inner_property_item, is_default_constructor, is_enum_constant, is_initializer,
    is_static_inner_member, lower_kotlin_default,
};
mod pat;
mod scope_index;
mod scopes;
mod source_map;
mod sparse;
mod stmt;
mod walk;

pub use binding::{AnnotationRef, Binding, CatchClause, Label, MatchArm};
pub use bodies::{
    annotation_sites, class_init_property_values, declared_bodies, file_annotation_bodies,
    file_field_initializers, file_functions, inner_class_bodies,
};
pub use contracts::{file_contracts, function_contract};
pub use def_id::{DefId, DefKind, MemberId};
pub use expr::{
    BinaryOp, ClassRefTarget, Expr, ForEachOp, FunctionSignature, Literal, LiteralKind,
    MISSING_NAME, Path, UnaryOp,
};
pub use inference::{
    CapturedIt, ClassImplicitParams, CompoundAssignOperator, ExprTypeMap, ImplicitParam,
    ImplicitReturnRead, InferenceExtras, InferenceResult, LambdaReceiverEntry, LoopJump,
    NonLocalLoopJump, SolvedTypeArgs, TypeName, TypeRefSource,
};
pub use narrowing::{Facts, NarrowRoot, NarrowTarget, Narrowing, PropertyReceiver, WhenCase};
pub use pat::Pat;
pub use scopes::{
    BodyScopes, ImplicitReceiver, ImplicitReceiverKind, IntroductionRule, PatternIntroduction,
    ScopeData, ScopeIdx, ScopeKind,
};
pub use source_map::{
    BodySites, BodySourceMap, CaseLabelSite, CatchSite, ConventionSite, ConventionSiteKind,
    CreationSite, CstPtr, ExplicitTypeArgument, IMPLICIT_PARAMETER, ImplicitVariable,
    IntersectionCastSite, JavaSites, JavacSite, KotlinSites, LocalClassSite, MethodRefSite,
    ParameterlessLambda, ResourceClose, SafeVarargsParameter, SwitchCaseSite,
};
pub use sparse::{SparseKey, SparseMap, SparseSet};
pub use stmt::Stmt;
pub use walk::{HirNode, WalkStep, each_child, each_pat_expr, walk_body};

pub use vlie_common::FileId;
pub use vlie_def::{ItemLoc, PackageName, TypeRef};

use la_arena::{Arena, ArenaMap};
use std::sync::Arc;

pub type ExprId<'db> = la_arena::Idx<Expr<'db>>;
pub type PatId<'db> = la_arena::Idx<Pat<'db>>;
pub type StmtId<'db> = la_arena::Idx<Stmt<'db>>;
pub type BindingId<'db> = la_arena::Idx<Binding<'db>>;
pub type LabelId = la_arena::Idx<Label>;
pub type MatchArmId<'db> = la_arena::Idx<MatchArm<'db>>;
pub type CatchClauseId<'db> = la_arena::Idx<CatchClause<'db>>;

/// The address of a body: the file, the class or top-level function the
/// body is in, what within it the body belongs to, and the path through the
/// classes declared inside bodies to the body itself. Two bodies with the
/// same address intern to one `FunctionLoc`.
///
/// An annotation body's owner, [`BodyOwner::Annotations`], or a script's
/// executable statement body, [`BodyOwner::Script`], may stand in
/// the file's own scope: a [`BodyOwner::Member`],
/// [`BodyOwner::DefaultConstructor`] or [`BodyOwner::ClassInit`] owner needs
/// a class or function, so its `item_loc` is `Some`.
/// [`FunctionLoc::of_member`], [`FunctionLoc::class_init`] and
/// [`FunctionLoc::annotations`] build only valid addresses; a caller of
/// `FunctionLoc::new` keeps the rule itself, and lowering yields the empty
/// body for an address that breaks it.
///
/// The address is injective: [`function_body`] lowers exactly one body for
/// each, so a [`ScopeIdx`] minted by `function_body(db, func)` always indexes
/// that body's scope tree.
#[salsa::interned(debug)]
pub struct FunctionLoc {
    #[returns(clone)]
    pub file: FileId,
    /// The class whose member the body is, or the top-level function it is;
    /// `None` for the file's own scope, which names no class and holds
    /// annotation bodies or executable script statements. `as_ref`
    /// avoids cloning the heap-allocated nesting inside `ItemLoc` on every
    /// getter call.
    #[returns(as_ref)]
    pub item_loc: Option<ItemLoc>,
    /// What within [`FunctionLoc::item_loc`] the body belongs to.
    #[returns(copy)]
    pub owner: BodyOwner,
    /// The path from the item-tree member's body to this body, `None` for
    /// the member's own and never empty otherwise. Each [`InnerStep`] names a
    /// class the previous body declares, an anonymous class or object literal
    /// or a local class, by its index in `Body.anonymous_classes` or
    /// `Body.local_classes`, and the member of it whose body is the next: a
    /// method or constructor, a field's initializer or an initializer block.
    /// [`FunctionLoc::child`] builds a path.
    #[returns(ref)]
    pub inner_path: Option<Box<[InnerStep]>>,
}

pub use vlie_salsa::{Annotated, BodyOwner, InnerClass, InnerMember, InnerStep};

impl<'db> FunctionLoc<'db> {
    /// Trace execution for this body using its immutable address and its file's
    /// observational path, without forcing any declaration or body query.
    #[inline]
    pub fn stage_span(
        self,
        db: &'db dyn vlie_salsa::Db,
        stage: &'static str,
        query: &'static str,
    ) -> Option<vlie_common::stage_spans::StageSpan<'db>> {
        vlie_common::stage_spans::stage_span(stage, query, || {
            let file = db.lookup_file(self.file(db));
            let path = file.map_or("<missing>", |file| file.trace_path(db));
            let function = format!(
                "{:?}/{:?}/{:?}",
                self.item_loc(db),
                self.owner(db),
                self.inner_path(db)
            );
            (path, Some(function))
        })
    }

    /// [`FunctionLoc::inner_path`] as a slice, empty for a member of a class
    /// the item tree declares.
    pub fn inner(self, db: &'db dyn vlie_salsa::Db) -> &'db [InnerStep] {
        self.inner_path(db).as_deref().unwrap_or_default()
    }

    /// The last step of [`FunctionLoc::inner`]: the class declared inside a
    /// body that this body is a member of, and which member. `None` for a
    /// member of a class the item tree declares.
    pub fn inner_step(self, db: &'db dyn vlie_salsa::Db) -> Option<InnerStep> {
        self.inner(db).last().copied()
    }

    /// The body that declares the class this body is a member of: `self`
    /// without its last step, or `self` for a member of a class the item
    /// tree declares.
    pub fn parent(self, db: &'db dyn vlie_salsa::Db) -> FunctionLoc<'db> {
        let inner = self.inner(db);
        let Some((_, outer)) = inner.split_last() else {
            return self;
        };
        FunctionLoc::new(
            db,
            self.file(db),
            self.item_loc(db).cloned(),
            self.owner(db),
            (!outer.is_empty()).then(|| outer.into()),
        )
    }

    /// The same body as the file that declares it addresses it: `self` in
    /// [`vlie_salsa::declaring_file`], so the views of one common file agree.
    pub fn declared(self, db: &'db dyn vlie_salsa::Db) -> FunctionLoc<'db> {
        let file = self.file(db);
        let declaring = vlie_salsa::declaring_file(db, file);
        if declaring == file {
            return self;
        }
        FunctionLoc::new(
            db,
            declaring,
            self.item_loc(db).cloned(),
            self.owner(db),
            self.inner_path(db).clone(),
        )
    }

    /// The body of member `index` of the class `item_loc` names, or of the
    /// top-level function it names when `index` is 0.
    pub fn of_member(
        db: &'db dyn vlie_salsa::Db,
        file: FileId,
        item_loc: ItemLoc,
        index: u32,
    ) -> FunctionLoc<'db> {
        FunctionLoc::new(db, file, Some(item_loc), BodyOwner::Member(index), None)
    }

    /// The executable statements of a Kotlin script in its own file scope.
    pub fn script(db: &'db dyn vlie_salsa::Db, file: FileId) -> FunctionLoc<'db> {
        FunctionLoc::new(db, file, None, BodyOwner::Script, None)
    }

    /// The initialization body of the Kotlin class `item_loc` names: its
    /// property initializers, property delegates and `init` blocks, which
    /// [`function_body`] lowers as one block with the primary constructor's
    /// parameters as parameters.
    pub fn class_init(
        db: &'db dyn vlie_salsa::Db,
        file: FileId,
        item_loc: ItemLoc,
    ) -> FunctionLoc<'db> {
        FunctionLoc::new(db, file, Some(item_loc), BodyOwner::ClassInit, None)
    }

    /// The body of the getter or, when `setter`, of the setter of the
    /// Kotlin property at `property` of the class `item_loc` names, or of the
    /// top-level property it names when `property` is 0.
    pub fn accessor(
        db: &'db dyn vlie_salsa::Db,
        file: FileId,
        item_loc: ItemLoc,
        property: u32,
        setter: bool,
    ) -> FunctionLoc<'db> {
        FunctionLoc::new(
            db,
            file,
            Some(item_loc),
            BodyOwner::Accessor { property, setter },
            None,
        )
    }

    /// The Kotlin property whose value or accessor this body is, in `tree`,
    /// the item tree of the body's file; `None` for any other body.
    pub fn property_item<'t>(
        self,
        db: &'db dyn vlie_salsa::Db,
        tree: &'t vlie_def::ItemTree,
    ) -> Option<&'t vlie_def::PropertyItem> {
        if self.inner_path(db).is_some() {
            return None;
        }
        let loc = self.item_loc(db)?;
        if loc.nesting.is_empty()
            && let Some(vlie_def::Item::Property(property)) = tree.items.get(loc.top_level as usize)
        {
            return Some(property);
        }
        match self.class_member(db, tree)? {
            vlie_def::MemberItem::Property(property) => Some(property),
            _ => None,
        }
    }

    /// The index of the member whose body or accessor, or whose inner
    /// class's body, this is; `None` for a default constructor's, a class initialization or an
    /// annotation body.
    pub fn member(self, db: &'db dyn vlie_salsa::Db) -> Option<u32> {
        match self.owner(db) {
            BodyOwner::Member(index) => Some(index),
            BodyOwner::Accessor { property, .. } => Some(property),
            BodyOwner::Script
            | BodyOwner::DefaultConstructor
            | BodyOwner::ClassInit
            | BodyOwner::Annotations(_) => None,
        }
    }

    /// The member [`FunctionLoc::member`] names in `tree`, the item tree of
    /// the body's file; `None` for a body of no member.
    pub fn class_member<'t>(
        self,
        db: &'db dyn vlie_salsa::Db,
        tree: &'t vlie_def::ItemTree,
    ) -> Option<&'t vlie_def::MemberItem> {
        vlie_def::class_member(tree, self.item_loc(db)?, self.member(db)?)
    }

    /// The method [`FunctionLoc::member`] names in `tree`, the item tree of
    /// the body's file, or the top-level function the body is; `None` for a
    /// body of no method.
    pub fn function_item<'t>(
        self,
        db: &'db dyn vlie_salsa::Db,
        tree: &'t vlie_def::ItemTree,
    ) -> Option<&'t vlie_def::FunctionItem> {
        vlie_def::function_item(tree, self.item_loc(db)?, self.member(db)?)
    }

    /// The declaration of the function whose body this is: the item tree's
    /// for a top-level function or a member method, read from `tree`, the
    /// item tree of the body's file, and the method's own for a member of a
    /// class declared inside a body. `None` for a body of no function.
    pub fn declaration<'t>(
        self,
        db: &'db dyn vlie_salsa::Db,
        tree: &'t vlie_def::ItemTree,
    ) -> Option<std::borrow::Cow<'t, vlie_def::FunctionItem>> {
        if self.inner_step(db).is_some() {
            return anonymous_method_item(db, self).map(std::borrow::Cow::Owned);
        }
        self.function_item(db, tree).map(std::borrow::Cow::Borrowed)
    }

    /// The class declared inside a body that this body is a member of.
    pub fn inner_class(self, db: &'db dyn vlie_salsa::Db) -> Option<InnerClass> {
        self.inner_step(db).map(|step| step.class)
    }

    /// The position among its class's methods of the method this body is,
    /// when it is one of a class declared inside a body.
    pub fn inner_method_index(self, db: &'db dyn vlie_salsa::Db) -> Option<u32> {
        match self.inner_step(db)?.member {
            InnerMember::Method(index) => Some(index),
            InnerMember::Field(_)
            | InnerMember::Initializer(_)
            | InnerMember::DefaultConstructor
            | InnerMember::ClassInit
            | InnerMember::Property(_)
            | InnerMember::Accessor { .. }
            | InnerMember::Annotations => None,
        }
    }

    /// The body of annotation element values that `annotated`, in the class
    /// `scope` names, writes, or in the file's own scope when `scope` is
    /// `None` (ADR-0766).
    pub fn annotations(
        db: &'db dyn vlie_salsa::Db,
        file: FileId,
        scope: Option<ItemLoc>,
        annotated: Annotated,
    ) -> FunctionLoc<'db> {
        FunctionLoc::new(db, file, scope, BodyOwner::Annotations(annotated), None)
    }

    /// What this body holds the annotation element values of, or `None`
    /// when it is no annotation body.
    pub fn annotated(self, db: &'db dyn vlie_salsa::Db) -> Option<Annotated> {
        if self.inner_path(db).is_some() {
            return None;
        }
        match self.owner(db) {
            BodyOwner::Annotations(annotated) => Some(annotated),
            BodyOwner::Member(_)
            | BodyOwner::Script
            | BodyOwner::DefaultConstructor
            | BodyOwner::ClassInit
            | BodyOwner::Accessor { .. } => None,
        }
    }

    /// Whether the body's scope is its file's own, which names no class.
    pub fn in_file_scope(self, db: &'db dyn vlie_salsa::Db) -> bool {
        self.item_loc(db).is_none()
    }

    /// The body `self` extended by `step`: a member of a class this body
    /// declares.
    pub fn child(self, db: &'db dyn vlie_salsa::Db, step: InnerStep) -> FunctionLoc<'db> {
        let mut inner = self.inner(db).to_vec();
        inner.push(step);
        FunctionLoc::new(
            db,
            self.file(db),
            self.item_loc(db).cloned(),
            self.owner(db),
            Some(inner.into_boxed_slice()),
        )
    }
}

/// A set of a body's expressions, kept sorted, so asking whether an
/// expression is in it is a binary search rather than a scan: the CFG
/// builder, flow diagnostics and inference ask it for each loop, statement or
/// call of a body, which a scan would make cost the body's size each time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExprSet<'db>(Box<[ExprId<'db>]>);

impl<'db> ExprSet<'db> {
    /// Whether `expr` is in the set.
    pub fn contains(&self, expr: &ExprId<'db>) -> bool {
        self.0.binary_search(expr).is_ok()
    }
}

impl<'db> From<Vec<ExprId<'db>>> for ExprSet<'db> {
    fn from(mut exprs: Vec<ExprId<'db>>) -> Self {
        exprs.sort_unstable();
        exprs.dedup();
        Self(exprs.into_boxed_slice())
    }
}

#[derive(Clone, Default, PartialEq)]
pub struct Body<'db> {
    pub exprs: Arena<Expr<'db>>,
    pub pats: Arena<Pat<'db>>,
    pub stmts: Arena<Stmt<'db>>,
    pub bindings: Arena<Binding<'db>>,
    pub labels: Arena<Label>,
    pub params: Box<[PatId<'db>]>,
    /// The default value of each Kotlin parameter of `params` that has one,
    /// in order. It is evaluated before `body_expr`, in a call that omits the
    /// argument, and sees the parameters.
    pub param_defaults: Box<[(PatId<'db>, ExprId<'db>)]>,
    /// The element values of the annotations on the declarations the body
    /// makes: its locals, its lambdas' parameters and its local classes, and
    /// the inner class member it is the body of. A constant expression each,
    /// evaluated by no run, so flow analysis never sees them.
    pub annotation_values: Box<[ExprId<'db>]>,
    /// The bindings a Kotlin class initialization gives the member properties
    /// it initializes, and the body of a delegated property the property. No
    /// scope publishes them: a name of one resolves to the member, and
    /// [`Body::property_named`] finds the binding. Sorted by name, those of
    /// one name in declaration order, so a lookup is a binary search rather
    /// than a scan for each name the initialization reads.
    pub properties: Box<[BindingId<'db>]>,
    /// The primary constructor's parameters that declare a property of the
    /// class, in source order, in a body that binds them.
    pub constructor_properties: Box<[BindingId<'db>]>,
    /// The `lateinit` locals of a Kotlin body, in source order. A read of one
    /// before it is assigned throws at run time, so no flow analysis has to
    /// show that it is assigned.
    pub lateinit_locals: Box<[BindingId<'db>]>,
    /// The simple name of the class whose initialization the body is, which
    /// `this@Name` names the instance by. `None` for any other body.
    pub initialized_class: Option<smol_str::SmolStr>,
    /// `field`, in the body of a Kotlin accessor that reads or writes the
    /// property's backing field.
    pub backing_field: Option<BindingId<'db>>,
    /// The Kotlin calls that run a constructor on the instance under
    /// construction: the superclass's of a class header, the one a secondary
    /// constructor delegates to, and an enum entry's, each with the class it
    /// is a constructor of as written. It creates no other instance, so a
    /// rule about what may be instantiated doesn't apply to it.
    pub constructor_delegations: Box<[(ExprId<'db>, TypeRef)]>,
    /// `Some(id)` when the function has a body; `None` for abstract / interface / native /
    /// `expect` / Kotlin primary constructors and other declaration-only functions.
    /// `None` is the correct representation — `Expr::Missing` is reserved for genuine
    /// lowering failures where a body was expected but could not be produced.
    pub body_expr: Option<ExprId<'db>>,
    /// One entry per anonymous class / object-literal expression lowered in
    /// this body, in document order. `Expr::NewAnonymous::anonymous_type_id`
    /// for the Nth anonymous class carries `DeclOrigin::Anonymous { anon_index: N, .. }`,
    /// so `anonymous_classes[N]` is always the matching entry.
    pub anonymous_classes: Box<[AnonymousClassInfo]>,
    /// One entry per local class declaration (`class Foo { }` inside a Java method body)
    /// encountered during lowering, in document order.
    /// Local classes are items, not expressions; they are not emitted as statements.
    /// Type inference uses this list to resolve `new Foo()` expressions to the local type.
    pub local_classes: Box<[LocalClassInfo]>,
    /// `ExprId`s of the `ForUpdate` clause's statement-expressions for every basic
    /// `for (init; cond; update) body` lowered in this function.
    /// `lower_for_stmt` desugars the update clause into ordinary trailing statements
    /// of the loop body block, so the CFG builder threads it exactly like any other
    /// statement — including flagging it unreachable when the loop body diverges on
    /// every path (e.g. `for (...; ...; i++) { throw ...; }`). Per JLS §14.21,
    /// `ForUpdate` is a `StatementExpressionList`, not a `Statement`; the
    /// "unreachable statement is a compile-time error" rule applies only to
    /// `Statement`s, so `ForUpdate` is exempt. This list lets `J20001` skip these
    /// ids rather than teach the generic CFG builder a Java-grammar distinction it
    /// has no other reason to know.
    pub for_update_exprs: ExprSet<'db>,
    /// `ExprId`s of the synthetic `if (!cond) break` tests that `while`,
    /// `do`/`while` and basic `for` desugar their condition into.
    ///
    /// JLS §14.21 gives loops and `if` *opposite* treatment of a constant
    /// condition. A loop's is load-bearing: `while (true) { … }` never
    /// completes normally, which is what makes the statement after it
    /// unreachable. An `if`'s is the one deliberate exception in the whole
    /// rule — "the then-statement is reachable iff the if-then statement is
    /// reachable", written that way, the JLS says, to allow conditional
    /// compilation, so `if (false) { … }` and the `else` of `if (true)` stay
    /// reachable and must not be reported. Both arrive at the CFG builder as
    /// `Expr::If`, so this list is what tells the two apart.
    pub loop_condition_tests: ExprSet<'db>,
    /// The expression of every Java expression statement (JLS 14.8), the
    /// items of a basic `for`'s init and update lists included. Java lowers a
    /// statement that is not in a block, such as an unbraced `if` branch or
    /// loop body, to its expression alone, so this list is what still tells a
    /// discarded value apart from one a context reads: a signature-polymorphic
    /// invocation here is `void` (JLS 15.12.3).
    pub statement_exprs: ExprSet<'db>,
    /// The `let` statement that declares each local whose pattern is a plain
    /// binding, so a reader of one local's declaration finds it without
    /// scanning the body's statements.
    pub local_declarations: ArenaMap<BindingId<'db>, StmtId<'db>>,
}

/// How the selector of an [`Expr::SafeCall`] uses the value of its receiver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SafeSelector<'a, 'db> {
    /// `x?.p`: a read of a member of `x`.
    Property,
    /// `x?.f(a)`: a call of a member of `x` with `args`.
    Method { args: &'a [ExprId<'db>] },
    /// `x?.(f)(a)`: a call named `invoke` on the value `function`. Its first
    /// argument `receiver` is an [`Expr::NotNullAssert`] of `x`, and `args`
    /// holds the others.
    Invoke {
        function: ExprId<'db>,
        receiver: ExprId<'db>,
        args: &'a [ExprId<'db>],
    },
}

impl<'db> Body<'db> {
    /// The shape of `call`, the selector of a safe call on `receiver`. `None`
    /// when `call` has none of the shapes of [`SafeSelector`], or when an id
    /// that decides the shape is outside [`Body::exprs`].
    pub fn safe_selector(
        &self,
        receiver: ExprId<'db>,
        call: ExprId<'db>,
    ) -> Option<SafeSelector<'_, 'db>> {
        let expr = |id: ExprId<'db>| {
            let in_range = (id.into_raw().into_u32() as usize) < self.exprs.len();
            in_range.then(|| &self.exprs[id])
        };
        match expr(call)? {
            Expr::FieldAccess { receiver: read, .. } if *read == receiver => {
                Some(SafeSelector::Property)
            }
            Expr::Call {
                receiver: Some(target),
                args,
                ..
            } if *target == receiver => Some(SafeSelector::Method { args }),
            Expr::Call {
                receiver: Some(function),
                method_name,
                args,
                ..
            } if method_name == "invoke" => {
                let (&first, rest) = args.split_first()?;
                match expr(first)? {
                    Expr::NotNullAssert(passed) if *passed == receiver => {
                        Some(SafeSelector::Invoke {
                            function: *function,
                            receiver: first,
                            args: rest,
                        })
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The expressions evaluated from the top of the body, in order: each
    /// parameter's default value, then the body's own expression.
    pub fn roots(&self) -> impl Iterator<Item = ExprId<'db>> + '_ {
        self.param_defaults
            .iter()
            .map(|&(_, default)| default)
            .chain(self.body_expr)
    }

    /// The element values of every annotation in the body: those on
    /// declarations, then those on Kotlin expressions.
    pub fn annotation_arguments(&self) -> impl Iterator<Item = ExprId<'db>> + '_ {
        let on_expressions = self.exprs.iter().filter_map(|(_, expr)| match expr {
            Expr::Annotated { annotations, .. } => Some(annotations),
            _ => None,
        });
        self.annotation_values.iter().copied().chain(
            on_expressions
                .flatten()
                .flat_map(|annotation| annotation.arguments.iter().copied()),
        )
    }

    /// The class whose constructor the call `expr` runs on the instance under
    /// construction, as written.
    pub fn delegated_class(&self, expr: ExprId<'db>) -> Option<&TypeRef> {
        self.constructor_delegations
            .iter()
            .find(|(call, _)| *call == expr)
            .map(|(_, class)| class)
    }

    /// The binding of the member property `name` this body initializes, the
    /// first one when several have the name.
    pub fn property_named(&self, name: &str) -> Option<BindingId<'db>> {
        let name_of = |binding: BindingId<'db>| self.bindings[binding].name.as_str();
        let at = self.properties.partition_point(|&b| name_of(b) < name);
        let &binding = self.properties.get(at)?;
        (name_of(binding) == name).then_some(binding)
    }

    /// Whether `binding` is one of the member properties this body
    /// initializes.
    pub fn is_property(&self, binding: BindingId<'db>) -> bool {
        let key = |b: BindingId<'db>| (self.bindings[b].name.as_str(), b);
        let wanted = key(binding);
        self.properties
            .binary_search_by(|&b| key(b).cmp(&wanted))
            .is_ok()
    }
}

/// Lowering-time record of one method (or constructor) declared inside an
/// anonymous class or object literal.  Stored in `AnonymousClassInfo.methods`
/// so that `function_body` can locate the method's CST node without name resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnonMethodInfo {
    /// Simple name (e.g. `"run"`).
    pub name: smol_str::SmolStr,
    /// Points to the method declaration node (`METHOD_DECL` / `KT_FUN_DECL`).
    pub cst_ptr: CstPtr,
    pub has_expression_body: bool,
}

impl AnonMethodInfo {
    /// Whether it is a constructor, Java's or a Kotlin secondary one.
    pub fn is_constructor(&self) -> bool {
        matches!(
            self.cst_ptr.kind,
            vlie_common::SyntaxKind::CONSTRUCTOR_DECL
                | vlie_common::SyntaxKind::KT_SECONDARY_CONSTRUCTOR
        )
    }
}

/// Lowering-time record of one variable a Java field declaration of an
/// anonymous or local class declares, or of a constant of a local enum, whose
/// initializer is a body of its own addressed by [`InnerMember::Field`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InnerFieldInfo {
    /// The variable's simple name.
    pub name: smol_str::SmolStr,
    /// Points to the `FIELD_DECL` or `ENUM_CONSTANT` node that declares it.
    pub cst_ptr: CstPtr,
}

/// Lowering-time record of one property a Kotlin class body inside a body
/// declares, whose value and accessors are bodies of their own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InnerPropertyInfo {
    /// The property's simple name.
    pub name: smol_str::SmolStr,
    /// Points to the `KT_PROPERTY_DECL` node.
    pub cst_ptr: CstPtr,
    /// Whether the property's initializer or delegate determines its omitted type.
    pub implicit_value: bool,
    /// The range of its getter with a body, [`InnerMember::Accessor`].
    pub getter: Option<rowan::TextRange>,
    /// The range of its setter with a body.
    pub setter: Option<rowan::TextRange>,
}

/// The bodies an anonymous or local class declares besides its methods: a
/// Java field's initializer and initializer block each, a Kotlin property's
/// value and accessors, in document order, and a Kotlin class's
/// initialization.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InnerBodies {
    /// One entry per variable the class's field declarations declare, then
    /// one per constant of an enum, indexed by [`InnerMember::Field`].
    pub fields: Box<[InnerFieldInfo]>,
    /// Points to each `INITIALIZER` node, indexed by
    /// [`InnerMember::Initializer`].
    pub initializers: Box<[CstPtr]>,
    /// One entry per Kotlin property, indexed by [`InnerMember::Property`].
    pub properties: Box<[InnerPropertyInfo]>,
    /// The range of each part of the class that creating a Kotlin instance
    /// runs, in that order, which together are the one body
    /// [`InnerMember::ClassInit`] names. Empty when there is none.
    pub class_init: Box<[rowan::TextRange]>,
    /// The range of each annotation whose values are in the one body
    /// [`InnerMember::Annotations`] names. Empty when there is none.
    pub annotations: Box<[rowan::TextRange]>,
}

impl InnerBodies {
    /// Each body of a class with these bodies and `methods`, but a default
    /// constructor, with the range of the source it is lowered from: the
    /// methods and constructors, the field initializers, the initializer
    /// blocks, each part of a Kotlin class's initialization, the accessors,
    /// then the annotations on the declarations that are none of these.
    pub fn sites(
        &self,
        methods: &[AnonMethodInfo],
    ) -> impl Iterator<Item = (InnerMember, rowan::TextRange)> {
        let methods = (0..)
            .zip(methods)
            .map(|(i, method)| (InnerMember::Method(i), method.cst_ptr.range));
        let fields = (0..)
            .zip(&self.fields)
            .map(|(i, field)| (InnerMember::Field(i), field.cst_ptr.range));
        let initializers = (0..)
            .zip(&self.initializers)
            .map(|(i, ptr)| (InnerMember::Initializer(i), ptr.range));
        let class_init = self
            .class_init
            .iter()
            .map(|&part| (InnerMember::ClassInit, part));
        let accessors = (0..).zip(&self.properties).flat_map(|(property, info)| {
            [(info.getter, false), (info.setter, true)]
                .into_iter()
                .filter_map(move |(range, setter)| {
                    Some((InnerMember::Accessor { property, setter }, range?))
                })
        });
        methods
            .chain(fields)
            .chain(initializers)
            .chain(class_init)
            .chain(accessors)
            .chain(
                self.annotations
                    .iter()
                    .map(|&annotation| (InnerMember::Annotations, annotation)),
            )
    }
}

/// Lowering-time record of a named local class declared inside a method body
/// (`class Foo { ... }` inside a Java block). Not emitted as a statement —
/// type inference reads this list to resolve `new Foo()` to the local type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalClassInfo {
    /// The simple class name (e.g. `"SneakyThrower"`).
    pub name: smol_str::SmolStr,
    /// Points to the `CLASS_DECL` node in the CST.
    pub declaration_site: CstPtr,
    /// Methods and constructors declared inside the local class body, in
    /// document order; a constructor's `cst_ptr` is a `CONSTRUCTOR_DECL`.
    pub methods: Box<[AnonMethodInfo]>,
    /// The field initializers and initializer blocks of the class body.
    pub bodies: InnerBodies,
    /// `None` for a class declared directly in a method body; `Some(i)` for
    /// a *member type* of the entry at index `i` (`class Outer { class Inner
    /// {} }`, both inside one method).
    ///
    /// Member types are registered as sibling entries in the same function's
    /// list rather than as a nested `DeclOrigin` shape — see
    /// `project/specs/SPC-0720-declprovider-and-queries.md`
    /// § "Local and anonymous classes". Any consumer that scans
    /// `local_classes` by name must filter on this: JLS §8.1.3 puts a member
    /// type in scope only within its own class's body, so a flat scan would
    /// wrongly resolve it from the enclosing method.
    pub parent_local_index: Option<u32>,
    /// `Some(i)` for a member type of the anonymous class at index `i` of
    /// the same body's `anonymous_classes` (`new Base() { class Entry {} }`),
    /// `None` otherwise. Such a type is in scope only within that anonymous
    /// class's body (JLS 8.1.3, 15.9.5), and its captures come from where the
    /// anonymous class is created; a member type of it carries the chain
    /// through `parent_local_index` instead.
    pub parent_anonymous_index: Option<u32>,
    /// The class's own declared type parameters (`class Foo<T> { … }`), in
    /// declaration order.
    ///
    /// Without these, a generic local class's `extends`/`implements` clause
    /// could not be resolved with its own `T` bound to anything: the
    /// supertype closure contributed `Interface<T>` where the subtype had
    /// supplied `Interface<Concrete>`. See
    /// `project/specs/SPC-0720-declprovider-and-queries.md`
    /// § "Local and anonymous classes".
    pub type_params: Box<[vlie_def::TypeParam]>,
    /// `extends` clause, for a local `class` only (an interface's own
    /// `extends` list is a second interface list, folded into `interfaces`).
    pub superclass: Option<TypeRef>,
    /// `implements` clause (plus, for a local `interface`, its own `extends`
    /// list — JLS: an interface's superinterfaces).
    pub interfaces: Box<[TypeRef]>,
    /// Which kind of class it declares, which decides its implicit
    /// superclass: `Enum<E>` for an enum (JLS 8.9), `Record` for a record
    /// (JLS 8.10), `Object` otherwise.
    pub kind: vlie_def::ClassKind,
}

/// Lowering-time record of one anonymous class or object-literal expression.
///
/// Backs the lazy `anonymous_type_decl` query's `DeclProvider` for the
/// corresponding `TypeId`. See `project/specs/SPC-0610-hir-and-lowering.md`
/// § Anonymous and local classes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnonymousClassInfo {
    pub base_type: TypeRef,
    /// The supertypes a Kotlin object expression lists after `base_type`,
    /// such as `B` in `object : A(), B {}`; always empty for Java, whose
    /// anonymous class extends or implements one type.
    pub other_supertypes: Box<[TypeRef]>,
    /// Whether a Java creation writes `base_type`'s arguments as a diamond,
    /// `new Box<>() {}`, which infers them, where `new Box() {}` names
    /// `Box` raw (JLS 15.9.3, 4.8).
    pub diamond: bool,
    /// Whether a Java creation is qualified, `outer.new Inner() {}`, so that
    /// `base_type` names a member class of the outer instance's type, which
    /// the creating body's inference resolves (JLS 15.9.1), and not a class
    /// in scope where the creation is written.
    pub qualified: bool,
    pub declaration_site: Option<CstPtr>,
    /// Methods (and constructors) declared in document order inside the anonymous
    /// class body. Index N is `InnerMember::Method(N)` in the last step of the
    /// child `FunctionLoc`'s path.
    pub methods: Box<[AnonMethodInfo]>,
    /// The field initializers and initializer blocks of the class body.
    pub bodies: InnerBodies,
}

impl AnonymousClassInfo {
    /// Whether this is the class body of a Java enum constant, which extends
    /// the constant's own enum (JLS 8.9.1).
    pub fn is_enum_constant_body(&self) -> bool {
        self.declaration_site
            .as_ref()
            .is_some_and(|site| site.kind == vlie_common::SyntaxKind::ENUM_CONSTANT)
    }
}

#[derive(Clone, PartialEq)]
pub struct BodyWithSourceMap<'db> {
    pub body: Body<'db>,
    pub source_map: BodySourceMap<'db>,
    /// Scope tree built during lowering — maps every `ExprId`/`StmtId` to its
    /// enclosing scope. See `project/specs/SPC-0600-name-resolution.md`.
    pub scopes: BodyScopes<'db>,
}

/// The range of each declaration's name in `file`, indexed by the
/// [`vlie_def::FileAstId`] the item tree gives the declaration.
///
/// A diagnostic in another file points here for a related location, such as
/// the method an override conflicts with (REQ-3420). The item tree holds no
/// ranges, so an edit that only moves a declaration leaves it unchanged; this
/// query alone reruns. A declaration with no name node maps to its own range.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn decl_name_ranges(
    db: &dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
) -> Arc<[rowan::TextRange]> {
    let root = vlie_parser::queries::full_cst(db, file).cst();
    vlie_def::declaration_nodes(&root, file.language(db))
        .iter()
        .map(|node| {
            let range = node
                .children()
                .find(|c| {
                    matches!(
                        c.kind(),
                        vlie_common::SyntaxKind::NAME | vlie_common::SyntaxKind::KT_NAME
                    )
                })
                .map_or_else(|| node.text_range(), |name| name.text_range());
            vlie_parser::positioning::significant_range(&root, range)
        })
        .collect()
}

// SAFETY: `unsafe(non_salsa_values)` suppresses the generated `SalsaValue`
// retention check for this query's output. The blocker is `la_arena`: the
// body's arenas (`la_arena::Arena<T>`), its source map's back maps
// (`la_arena::ArenaMap<Idx<T>, V>`) and its ids (`ExprId`, `PatId`, `StmtId`,
// `BindingId`, `ScopeIdx`, each a `la_arena::Idx<T>`) are foreign types Salsa
// does not implement the trait for, which the orphan rule keeps this crate
// from doing. The requirement itself holds: an `Idx<T>` is a `u32` plus a
// `PhantomData<fn() -> T>` and holds no `T`, an `Arena<T>` or `ArenaMap` owns
// its elements, and every element is owned data, a `CstPtr` or an interned
// handle, so nothing borrows storage a later revision could replace.
/// The body `func` addresses, lowered from its file's tree: a member's or
/// top-level function's body, a default constructor's, an annotation body,
/// a member of a class declared inside a body, or, for a
/// [`BodyOwner::ClassInit`] address, a Kotlin class's initialization body.
/// Each address lowers to exactly one body, so the scope indices the body's
/// [`BodyScopes`] mint are valid against `function_body(db, func)` and no
/// other body. An address that names nothing lowers to the empty body.
#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub fn function_body<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
) -> Arc<BodyWithSourceMap<'db>> {
    let _stage = func.stage_span(db, "lowering", "function_body");
    use vlie_common::counters::AnalysisPhase;
    vlie_common::alloc_stats::measure_allocs(vlie_common::alloc_stats::Phase::Lower, || {
        vlie_common::phase_spans::phase_span(AnalysisPhase::ItemTree, || {
            let body = lower::lower_function_body(db, func);
            if func.owner(db) == BodyOwner::ClassInit && func.inner_path(db).is_none() {
                counters::CLASS_INIT_BODIES_LOWERED.incr();
            } else {
                counters::BODIES_LOWERED.incr();
            }
            counters::EXPRS_LOWERED.add(body.body.exprs.len() as u64);
            body
        })
    })
}

/// The syntax sites inference reads of [`function_body`]`(func)`, recorded
/// from the file's tree apart from the body (ADR-0862).
///
/// A reader of the body alone, such as scopes, navigation or flow, doesn't
/// pay for them: only a check that reads a site runs this, and the sites key
/// the body's own expression ids, since this reads that body.
// SAFETY: `unsafe(non_salsa_values)` suppresses the generated `SalsaValue`
// retention check for this query's output. The blockers are foreign types
// Salsa does not implement the trait for, which the orphan rule keeps this
// crate from doing: the HIR ids that key the maps and sets of `BodySites`
// (`ExprId`, `PatId`, `BindingId`, each a `la_arena::Idx<T>`), and the
// `text_size::TextRange`, `TextSize` and `SmolStr` values beside them. An
// `Idx<T>` is a `u32` plus a `PhantomData<fn() -> T>` with no borrow, a
// `TextRange` or `TextSize` is plain offsets, a `SmolStr` is `'static` and
// owns its bytes, and every other value is an owned site record.
#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub fn body_sites<'db>(db: &'db dyn vlie_salsa::Db, func: FunctionLoc<'db>) -> Arc<BodySites<'db>> {
    let body = function_body(db, func);
    Arc::new(lower::record_sites(db, func, &body))
}

/// Validate HIR arena consistency: every `ExprId`/`PatId`/`StmtId`/`BindingId`/`LabelId`
/// referenced from any node must resolve within the corresponding arena, and every
/// `Expr::SafeCall::call` must have one of the shapes of [`SafeSelector`].
///
/// Used by corpus verification and strict CLI checks.
/// Returns a list of human-readable violation strings; empty means the body is consistent.
pub fn validate_body<'db>(body: &Body<'db>) -> Vec<String> {
    let mut violations: Vec<String> = Vec::new();

    macro_rules! check_expr {
        ($id:expr, $ctx:expr) => {
            if $id.into_raw().into_u32() as usize >= body.exprs.len() {
                violations.push(format!(
                    "{}: ExprId {:?} out of range (len={})",
                    $ctx,
                    $id,
                    body.exprs.len()
                ));
            }
        };
    }
    macro_rules! check_pat {
        ($id:expr, $ctx:expr) => {
            if $id.into_raw().into_u32() as usize >= body.pats.len() {
                violations.push(format!(
                    "{}: PatId {:?} out of range (len={})",
                    $ctx,
                    $id,
                    body.pats.len()
                ));
            }
        };
    }
    macro_rules! check_stmt {
        ($id:expr, $ctx:expr) => {
            if $id.into_raw().into_u32() as usize >= body.stmts.len() {
                violations.push(format!(
                    "{}: StmtId {:?} out of range (len={})",
                    $ctx,
                    $id,
                    body.stmts.len()
                ));
            }
        };
    }
    macro_rules! check_binding {
        ($id:expr, $ctx:expr) => {
            if $id.into_raw().into_u32() as usize >= body.bindings.len() {
                violations.push(format!(
                    "{}: BindingId {:?} out of range (len={})",
                    $ctx,
                    $id,
                    body.bindings.len()
                ));
            }
        };
    }
    macro_rules! check_label {
        ($id:expr, $ctx:expr) => {
            if $id.into_raw().into_u32() as usize >= body.labels.len() {
                violations.push(format!(
                    "{}: LabelId {:?} out of range (len={})",
                    $ctx,
                    $id,
                    body.labels.len()
                ));
            }
        };
    }

    // body_expr — None is valid (abstract / no-body function)
    if let Some(body_expr) = body.body_expr {
        check_expr!(body_expr, "body_expr");
    }

    // params
    for (i, &pat_id) in body.params.iter().enumerate() {
        check_pat!(pat_id, format!("params[{i}]"));
    }
    for (i, &value) in body.annotation_values.iter().enumerate() {
        check_expr!(value, format!("annotation_values[{i}]"));
    }
    for (i, &(pat_id, default)) in body.param_defaults.iter().enumerate() {
        check_pat!(pat_id, format!("param_defaults[{i}]"));
        check_expr!(default, format!("param_defaults[{i}]"));
    }

    // Kotlin properties and constructor delegations
    for (i, &binding) in body.properties.iter().enumerate() {
        check_binding!(binding, format!("properties[{i}]"));
    }
    for (i, &binding) in body.lateinit_locals.iter().enumerate() {
        check_binding!(binding, format!("lateinit_locals[{i}]"));
    }
    if let Some(field) = body.backing_field {
        check_binding!(field, "backing_field");
    }
    for (i, (call, _)) in body.constructor_delegations.iter().enumerate() {
        check_expr!(*call, format!("constructor_delegations[{i}]"));
    }

    // Walk all expressions
    for (expr_id, expr) in body.exprs.iter() {
        let ctx = format!("expr[{expr_id:?}]");
        match expr {
            Expr::Missing
            | Expr::Literal(_)
            | Expr::Path(_)
            | Expr::This { .. }
            | Expr::Super { .. }
            | Expr::ClassLiteral(_)
            | Expr::ClassRef(ClassRefTarget::Type(_))
            | Expr::Foreign(_) => {}
            Expr::LocalRef(b) => check_binding!(*b, ctx),
            Expr::Call {
                receiver,
                args,
                outer,
                ..
            } => {
                if let Some(o) = outer {
                    check_expr!(*o, ctx);
                }
                if let Some(r) = receiver {
                    check_expr!(*r, ctx);
                }
                for &a in args.iter() {
                    check_expr!(a, ctx);
                }
            }
            Expr::FieldAccess { receiver, .. } => check_expr!(*receiver, ctx),
            Expr::Index { base, index } => {
                check_expr!(*base, ctx);
                check_expr!(*index, ctx);
            }
            Expr::MethodRef { receiver, .. } => {
                if let Some(r) = receiver {
                    check_expr!(*r, ctx);
                }
            }
            Expr::BinaryOp { lhs, rhs, .. }
            | Expr::Assign {
                target: lhs,
                value: rhs,
            }
            | Expr::CompoundAssign {
                target: lhs,
                value: rhs,
                ..
            }
            | Expr::Elvis {
                expr: lhs,
                fallback: rhs,
            }
            | Expr::Synchronized {
                lock: lhs,
                body: rhs,
            } => {
                check_expr!(*lhs, ctx);
                check_expr!(*rhs, ctx);
            }
            Expr::SafeCall { receiver, call } => {
                check_expr!(*receiver, ctx);
                check_expr!(*call, ctx);
                if (call.into_raw().into_u32() as usize) < body.exprs.len()
                    && body.safe_selector(*receiver, *call).is_none()
                {
                    violations.push(format!(
                        "{ctx}: SafeCall target {call:?} must be Call or FieldAccess on its receiver {receiver:?}, or an invoke call that passes it first"
                    ));
                }
            }
            Expr::UnaryOp { expr: e, .. }
            | Expr::Throw(e)
            | Expr::NotNullAssert(e)
            | Expr::SuspendPoint(e)
            | Expr::Dynamic(e)
            | Expr::Opaque { expr: e, .. }
            | Expr::Spread(e)
            | Expr::Yield { value: e }
            | Expr::Cast { expr: e, .. }
            | Expr::PreIncrement { target: e }
            | Expr::PreDecrement { target: e }
            | Expr::PostIncrement { target: e }
            | Expr::PostDecrement { target: e } => {
                check_expr!(*e, ctx);
            }
            Expr::TypeCheck {
                expr: e,
                binding,
                pattern,
                ..
            } => {
                check_expr!(*e, ctx);
                if let Some(b) = binding {
                    check_binding!(*b, ctx);
                }
                if let Some(p) = pattern {
                    check_pat!(*p, ctx);
                }
            }
            Expr::If {
                condition,
                then_branch,
                else_branch,
            } => {
                check_expr!(*condition, ctx);
                check_expr!(*then_branch, ctx);
                if let Some(e) = else_branch {
                    check_expr!(*e, ctx);
                }
            }
            Expr::Loop {
                body: b,
                step,
                label,
            } => {
                check_expr!(*b, ctx);
                if let Some(s) = step {
                    check_expr!(*s, ctx);
                }
                if let Some(l) = label {
                    check_label!(*l, ctx);
                }
            }
            Expr::Break { label, value } => {
                if let Some(l) = label {
                    check_label!(*l, ctx);
                }
                if let Some(v) = value {
                    check_expr!(*v, ctx);
                }
            }
            Expr::Continue { label }
            | Expr::Return {
                target: label,
                value: None,
            } => {
                if let Some(l) = label {
                    check_label!(*l, ctx);
                }
            }
            Expr::Return {
                value: Some(v),
                target,
            } => {
                check_expr!(*v, ctx);
                if let Some(l) = target {
                    check_label!(*l, ctx);
                }
            }
            Expr::Block { stmts, tail, label } => {
                for &s in stmts.iter() {
                    check_stmt!(s, ctx);
                }
                if let Some(t) = tail {
                    check_expr!(*t, ctx);
                }
                if let Some(l) = label {
                    check_label!(*l, ctx);
                }
            }
            Expr::Match {
                scrutinee, arms, ..
            } => {
                check_expr!(*scrutinee, ctx);
                for arm in arms.iter() {
                    check_pat!(arm.pat, ctx);
                    if let Some(g) = arm.guard {
                        check_expr!(g, ctx);
                    }
                    check_expr!(arm.body, ctx);
                }
            }
            Expr::New { args, outer, .. } => {
                if let Some(o) = outer {
                    check_expr!(*o, ctx);
                }
                for &a in args.iter() {
                    check_expr!(a, ctx);
                }
            }
            Expr::ArrayNew {
                dimensions,
                initializer,
                ..
            } => {
                for &a in dimensions.iter().chain(initializer.iter()) {
                    check_expr!(a, ctx);
                }
            }
            Expr::NewAnonymous { args, .. }
            | Expr::ArrayInit { elements: args, .. }
            | Expr::StringConcat(args) => {
                for &a in args.iter() {
                    check_expr!(a, ctx);
                }
            }
            Expr::WhenIn {
                subject, container, ..
            } => {
                check_expr!(*subject, ctx);
                check_expr!(*container, ctx);
            }
            Expr::Lambda {
                params,
                body: b,
                label,
                ..
            } => {
                for &p in params.iter() {
                    check_pat!(p, ctx);
                }
                if let Some(l) = label {
                    check_label!(*l, ctx);
                }
                check_expr!(*b, ctx);
            }
            Expr::Assert { condition, message } => {
                check_expr!(*condition, ctx);
                if let Some(m) = message {
                    check_expr!(*m, ctx);
                }
            }
            Expr::ForEach { source, .. } => check_expr!(*source, ctx),
            Expr::Try {
                body: b,
                catches,
                finally,
                resource,
            } => {
                check_expr!(*b, ctx);
                if let Some(r) = resource {
                    check_binding!(*r, ctx);
                }
                for c in catches.iter() {
                    check_binding!(c.binding, ctx);
                    check_expr!(c.body, ctx);
                }
                if let Some(f) = finally {
                    check_expr!(*f, ctx);
                }
            }
            Expr::Annotated { expr: e, .. } | Expr::ClassRef(ClassRefTarget::Expr(e)) => {
                check_expr!(*e, ctx);
            }
        }
    }

    // Walk all statements
    for (stmt_id, stmt) in body.stmts.iter() {
        let ctx = format!("stmt[{stmt_id:?}]");
        match stmt {
            Stmt::Let {
                pat,
                initializer,
                delegate,
                ..
            } => {
                check_pat!(*pat, ctx);
                if let Some(i) = initializer {
                    check_expr!(*i, ctx);
                }
                if let Some(d) = delegate {
                    check_expr!(*d, ctx);
                }
            }
            Stmt::Expr(e) => check_expr!(*e, ctx),
        }
    }

    // Walk all patterns
    for (pat_id, pat) in body.pats.iter() {
        let ctx = format!("pat[{pat_id:?}]");
        match pat {
            Pat::Missing | Pat::Wild | Pat::Path(_) => {}
            Pat::Bind { binding, subpat } => {
                check_binding!(*binding, ctx);
                if let Some(s) = subpat {
                    check_pat!(*s, ctx);
                }
            }
            Pat::Literal(e) => check_expr!(*e, ctx),
            Pat::TypeTest { binding, .. } => {
                if let Some(b) = binding {
                    check_binding!(*b, ctx);
                }
            }
            Pat::Destructure { fields, .. } => {
                for &f in fields.iter() {
                    check_pat!(f, ctx);
                }
            }
            Pat::Or(pats) => {
                for &p in pats.iter() {
                    check_pat!(p, ctx);
                }
            }
        }
    }

    violations
}

/// Size this crate's memo capacities for `budget`.
pub fn set_memo_capacity(db: &mut dyn vlie_salsa::Db, budget: vlie_common::MemoBudget) {
    let Some(cap) = budget.capacity(128, 8) else {
        return;
    };
    function_body::set_lru_capacity(db, cap);
    contracts::set_memo_capacity(db, cap);
    body_sites::set_lru_capacity(db, cap);
    decl_name_ranges::set_lru_capacity(db, cap);
}

#[cfg(test)]
mod tests;
