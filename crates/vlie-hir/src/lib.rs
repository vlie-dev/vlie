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
pub mod counters;
mod def_id;
mod expr;
mod inference;
mod java_body_class_signature;
mod local_anon_lookup;
mod lower;
pub use java_body_class_signature::{
    BodyClassSignaturePlace, BodyClassSignatureType, java_body_class_signatures,
};
pub use local_anon_lookup::{
    anonymous_class_type_id, anonymous_member_type_index, body_class_type_id, class_type_params,
    declaring_body, enclosing_anonymous_index, inner_method_member, inner_method_owner_class,
    inner_method_type_params, is_inner_body_class, is_local_or_anonymous, local_class_item,
    local_class_type_id, local_field_type_ref, local_member_type_index, local_or_anon_member_field,
    local_or_anon_member_method, local_or_anon_member_type, local_or_anon_members,
    local_or_anon_method_item, local_or_anon_methods,
};
pub use lower::class_init::{ClassInitStep, class_init_sequence};
pub use lower::{
    FieldInit, FieldInitBody, anonymous_method_item, declaring_function, inner_field_item,
    inner_member_item, inner_method_info, is_default_constructor, is_enum_constant, is_initializer,
    is_static_inner_member, java_field_init_body, java_local_class_field_inits,
};
mod pat;
mod scope_index;
mod scopes;
mod source_map;
mod stmt;
mod walk;

pub use binding::{AnnotationRef, Binding, CatchClause, Label, MatchArm};
pub use def_id::{DefId, DefKind, MemberId};
pub use expr::{BinaryOp, Expr, Literal, LiteralKind, MISSING_NAME, Path, UnaryOp};
pub use inference::{
    CompoundAssignOperator, ExprTypeMap, ImplicitReturnRead, InferenceExtras, InferenceResult,
    SparseKey, SparseMap, SparseSet, TypeName, TypeRefSource,
};
pub use pat::Pat;
pub use scopes::{
    BodyScopes, ImplicitReceiver, ImplicitReceiverKind, IntroductionRule, PatternIntroduction,
    ScopeData, ScopeIdx, ScopeKind,
};
pub use source_map::{
    BodySites, BodySourceMap, CaseLabelSite, CatchSite, CreationSite, CstPtr, ExplicitTypeArgument,
    ImplicitVariable, JavaSites, JavacSite, KotlinSites, LocalClassSite, MethodRefSite,
    ResourceClose, SafeVarargsParameter, SwitchCaseSite,
};
pub use stmt::Stmt;
pub use walk::{HirNode, WalkStep, each_child, each_pat_expr, walk_body};

pub use vlie_common::FileId;
pub use vlie_def::{ItemLoc, PackageName, TypeRef};

use la_arena::Arena;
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
/// Only an annotation body's owner, [`BodyOwner::Annotations`], may stand in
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
    /// `None` for the file's own scope, which names no class and holds only
    /// annotation bodies: a top-level type's and the package's. `as_ref`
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

    /// The body of the default values the parameters of member `index` of
    /// the Kotlin class `item_loc` names write, or of the top-level
    /// function it names when `index` is 0.
    pub fn parameter_defaults(
        db: &'db dyn vlie_salsa::Db,
        file: FileId,
        item_loc: ItemLoc,
        index: u32,
    ) -> FunctionLoc<'db> {
        FunctionLoc::new(
            db,
            file,
            Some(item_loc),
            BodyOwner::ParameterDefaults(index),
            None,
        )
    }

    /// The body of the accessors the property member `index` of the Kotlin
    /// class `item_loc` names writes, or the top-level property it names
    /// when `index` is 0.
    pub fn accessors(
        db: &'db dyn vlie_salsa::Db,
        file: FileId,
        item_loc: ItemLoc,
        index: u32,
    ) -> FunctionLoc<'db> {
        FunctionLoc::new(db, file, Some(item_loc), BodyOwner::Accessors(index), None)
    }

    /// The index of the member whose body, or whose inner class's body, this
    /// is; `None` for a default constructor's, a class initialization, an
    /// annotation body, and the default values or accessors a member writes
    /// beside its own body.
    pub fn member(self, db: &'db dyn vlie_salsa::Db) -> Option<u32> {
        match self.owner(db) {
            BodyOwner::Member(index) => Some(index),
            BodyOwner::DefaultConstructor
            | BodyOwner::ClassInit
            | BodyOwner::Annotations(_)
            | BodyOwner::ParameterDefaults(_)
            | BodyOwner::Accessors(_) => None,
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

    /// The index of the member whose signature is in scope in this body:
    /// [`FunctionLoc::member`]'s, or the member that writes these default
    /// values or accessors.
    pub fn signature_member(self, db: &'db dyn vlie_salsa::Db) -> Option<u32> {
        match self.owner(db) {
            BodyOwner::ParameterDefaults(index) | BodyOwner::Accessors(index) => Some(index),
            _ => self.member(db),
        }
    }

    /// The function whose type parameters, receiver and parameters are in
    /// scope in this body: [`FunctionLoc::function_item`]'s, or the one whose
    /// parameters write these default values.
    pub fn signature_function<'t>(
        self,
        db: &'db dyn vlie_salsa::Db,
        tree: &'t vlie_def::ItemTree,
    ) -> Option<&'t vlie_def::FunctionItem> {
        vlie_def::function_item(tree, self.item_loc(db)?, self.signature_member(db)?)
    }

    /// The Kotlin property whose accessors this body holds.
    pub fn accessed_property<'t>(
        self,
        db: &'db dyn vlie_salsa::Db,
        tree: &'t vlie_def::ItemTree,
    ) -> Option<&'t vlie_def::PropertyItem> {
        let BodyOwner::Accessors(index) = self.owner(db) else {
            return None;
        };
        let loc = self.item_loc(db)?;
        if loc.nesting.is_empty()
            && let Some(vlie_def::Item::Property(property)) = tree.items.get(loc.top_level as usize)
        {
            return Some(property);
        }
        match vlie_def::class_member(tree, loc, index)? {
            vlie_def::MemberItem::Property(property) => Some(property),
            _ => None,
        }
    }

    /// The name and receiver type of the Kotlin extension function or
    /// property this body belongs to, whose receiver is `this` in it.
    pub fn extension<'t>(
        self,
        db: &'db dyn vlie_salsa::Db,
        tree: &'t vlie_def::ItemTree,
    ) -> Option<(&'t vlie_def::Name, &'t vlie_def::TypeRef)> {
        let (name, receiver) = match self.accessed_property(db, tree) {
            Some(property) => (&property.name, &property.receiver_type),
            None => {
                let function = self.signature_function(db, tree)?;
                (&function.name, &function.receiver_type)
            }
        };
        Some((name, receiver.as_ref()?))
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
            | InnerMember::DefaultConstructor => None,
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
            | BodyOwner::DefaultConstructor
            | BodyOwner::ClassInit
            | BodyOwner::ParameterDefaults(_)
            | BodyOwner::Accessors(_) => None,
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

#[derive(Clone, PartialEq)]
pub struct Body<'db> {
    pub exprs: Arena<Expr<'db>>,
    pub pats: Arena<Pat<'db>>,
    pub stmts: Arena<Stmt<'db>>,
    pub bindings: Arena<Binding<'db>>,
    pub labels: Arena<Label>,
    pub params: Box<[PatId<'db>]>,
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
    /// `for (init; cond; update) body` lowered in this function, in document order.
    /// `lower_for_stmt` desugars the update clause into ordinary trailing statements
    /// of the loop body block, so the CFG builder threads it exactly like any other
    /// statement — including flagging it unreachable when the loop body diverges on
    /// every path (e.g. `for (...; ...; i++) { throw ...; }`). Per JLS §14.21,
    /// `ForUpdate` is a `StatementExpressionList`, not a `Statement`; the
    /// "unreachable statement is a compile-time error" rule applies only to
    /// `Statement`s, so `ForUpdate` is exempt. This list lets `J20001` skip these
    /// ids rather than teach the generic CFG builder a Java-grammar distinction it
    /// has no other reason to know.
    pub for_update_exprs: Box<[ExprId<'db>]>,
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
    pub loop_condition_tests: Box<[ExprId<'db>]>,
    /// `ExprId`s of the `Expr::Loop` node for every `do`/`while` lowered in
    /// this function (Java's `lower_do_while_stmt`, Kotlin's counterpart).
    ///
    /// `do { body } while (cond)` desugars to `loop { body; if (!cond) break }`
    /// — the same shape `while` uses, just with `body` and the condition test
    /// swapped, so the generic CFG builder's `lower_loop` (one shared entry
    /// point doubling as both the loop header and `continue`'s target) is
    /// almost right for it too. JLS §14.16 pins the one place it isn't: an
    /// unlabeled `continue` in a `do`-`while` transfers to the condition
    /// test, not back to the top of `body` — `while`'s desugaring has the
    /// condition test *first*, so its header already *is* the condition
    /// test and reusing it for `continue` is correct there. A `do`-`while`'s
    /// header is the top of `body` instead, so reusing it for `continue`
    /// skipped straight back into `body`, and a `body` that only exits via
    /// `continue` or an early `return`/`throw` looked to the CFG like it
    /// could never reach the condition test at all — misreporting the code
    /// after the loop (reachable in Java whenever the condition can still be
    /// evaluated) as unreachable (J20001).
    ///
    /// This list lets the CFG builder give exactly these loops the
    /// alternate `lower_do_while_loop` treatment — a `continue` target
    /// distinct from the loop's entry block — without teaching `Expr::Loop`
    /// itself (and the ~14 other places that pattern-match it) a body shape
    /// it otherwise never needs to know about.
    pub do_while_loops: Box<[ExprId<'db>]>,
    /// The expression of every Java expression statement (JLS 14.8), the
    /// items of a basic `for`'s init and update lists included, in lowering
    /// order. Java lowers a statement that is not in a block, such as an
    /// unbraced `if` branch or loop body, to its expression alone, so this
    /// list is what still tells a discarded value apart from one a context
    /// reads: a signature-polymorphic invocation here is `void` (JLS 15.12.3).
    pub statement_exprs: Box<[ExprId<'db>]>,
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

/// Lowering-time record of one variable a Java field declaration of an
/// anonymous or local class declares, whose initializer is a body of its own
/// addressed by [`InnerMember::Field`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InnerFieldInfo {
    /// The variable's simple name.
    pub name: smol_str::SmolStr,
    /// Points to the `FIELD_DECL` node that declares it.
    pub cst_ptr: CstPtr,
}

/// The bodies a Java anonymous or local class declares besides its methods:
/// each field's initializer and each initializer block, in document order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InnerBodies {
    /// One entry per variable the class's field declarations declare,
    /// indexed by [`InnerMember::Field`].
    pub fields: Box<[InnerFieldInfo]>,
    /// Points to each `INITIALIZER` node, indexed by
    /// [`InnerMember::Initializer`].
    pub initializers: Box<[CstPtr]>,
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

/// The field initializers of a Java `file` as [`FunctionLoc`]s, one per field
/// of every class at any depth, anonymous and local classes' included: each
/// is a body in an assignment context whose target is the field's type (JLS
/// 8.3.2). A field without an initializer has an empty body. Each enum
/// constant is one too, whose body is the creation that initializes the
/// constant's implicit field (JLS 8.9.3). Empty for a Kotlin file.
pub fn file_field_initializers<'db>(
    db: &'db dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
) -> Vec<FunctionLoc<'db>> {
    let mut out = member_field_initializers(db, file);
    out.extend(
        java_inner_bodies(db, file)
            .into_iter()
            .filter(|func| is_inner_field(db, *func)),
    );
    out
}

/// The initialization bodies of a Kotlin `file` as [`FunctionLoc`]s: each
/// class's at any depth ([`BodyOwner::ClassInit`], its property initializers,
/// delegates and `init` blocks) and each top-level property's initializer.
/// Empty for a Java file, whose initializers [`file_field_initializers`]
/// and [`file_functions`] list. Requests that read what a name resolves to
/// search these bodies, and K10001 reports at their calls; the other semantic
/// checks don't list them.
pub fn file_kotlin_initializers<'db>(
    db: &'db dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
) -> Vec<FunctionLoc<'db>> {
    use vlie_def::{ClassItem, Item, MemberItem, queries::item_tree};

    fn class_inits<'db>(
        db: &'db dyn vlie_salsa::Db,
        file_id: vlie_salsa::FileId,
        cls: &ClassItem,
        loc: &ItemLoc,
        out: &mut Vec<FunctionLoc<'db>>,
    ) {
        out.push(FunctionLoc::class_init(db, file_id, loc.clone()));
        for (index, member) in cls.members.iter().enumerate() {
            if let MemberItem::Nested(inner) = member {
                class_inits(db, file_id, inner, &loc.clone().nested(index as u32), out);
            }
        }
    }

    if !matches!(
        file.language(db),
        vlie_common::Language::Kotlin | vlie_common::Language::KotlinScript
    ) {
        return Vec::new();
    }
    let tree = item_tree(db, file);
    let file_id = file.file_id(db);
    let mut out = Vec::new();
    for (top, item) in tree.items.iter().enumerate() {
        let loc = ItemLoc::top_level(top as u32);
        match item {
            Item::Class(cls) => class_inits(db, file_id, cls, &loc, &mut out),
            Item::Property(property) if property.has_initializer => {
                out.push(FunctionLoc::of_member(db, file_id, loc, 0));
            }
            _ => {}
        }
    }
    out
}

/// Whether `func` is the member listing of a Kotlin `init` block. The
/// [`BodyOwner::ClassInit`] body of its class lowers the block in the scope
/// of the primary constructor's parameters and the class's properties, which
/// the member's own body doesn't see, so a request that reads what a name
/// resolves to reads the class's body for it.
pub fn is_kotlin_init_block(db: &dyn vlie_salsa::Db, func: FunctionLoc<'_>) -> bool {
    use vlie_def::{Item, MemberItem, queries::item_tree};

    let BodyOwner::Member(index) = func.owner(db) else {
        return false;
    };
    let (Some(loc), None) = (func.item_loc(db), func.inner_path(db)) else {
        return false;
    };
    let Some(file) = db.lookup_file(func.file(db)) else {
        return false;
    };
    if !matches!(
        file.language(db),
        vlie_common::Language::Kotlin | vlie_common::Language::KotlinScript
    ) {
        return false;
    }
    let tree = item_tree(db, file);
    let class = if loc.nesting.is_empty() {
        match tree.items.get(loc.top_level as usize) {
            Some(Item::Class(class)) => class,
            _ => return false,
        }
    } else {
        match vlie_def::navigate_class_item(tree, loc) {
            Some(class) => class,
            None => return false,
        }
    };
    matches!(
        class.members.get(index as usize),
        Some(MemberItem::Initializer(_))
    )
}

/// The bodies of the default values and accessors a Kotlin `file`'s
/// declarations write, at any depth: one per function or constructor a
/// parameter of which writes a default value
/// ([`BodyOwner::ParameterDefaults`]), and one per property that writes an
/// accessor with a body ([`BodyOwner::Accessors`]). Empty for a Java file.
/// Requests that read what a name resolves to search these bodies, and
/// K10001 reports at their calls; the other semantic checks don't list
/// them.
pub fn file_kotlin_declaration_values<'db>(
    db: &'db dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
) -> Vec<FunctionLoc<'db>> {
    if !matches!(
        file.language(db),
        vlie_common::Language::Kotlin | vlie_common::Language::KotlinScript
    ) {
        return Vec::new();
    }
    lower::lower_kotlin::declaration_values::declaration_value_bodies(db, file)
}

/// The bodies of annotation element values of a Java `file` (ADR-0766), one
/// per declaration the item tree declares whose annotations, parameters'
/// annotations or element default give a value: each type at any depth, its
/// members and a record's components, and the package. Inference resolves
/// each in its declaration's scope, so every request that reads a body's
/// resolutions reads these. They hold no diagnostics of their own: the
/// semantic checks of element values report those, so [`file_functions`]
/// doesn't list them. Annotations inside a body, a local's or a local
/// class's, aren't listed. Empty for a Kotlin file.
pub fn file_annotation_bodies<'db>(
    db: &'db dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
) -> Vec<FunctionLoc<'db>> {
    use vlie_def::{Annotation, ClassItem, Item, MemberItem, queries::item_tree};

    fn gives_values(annotations: &[Annotation]) -> bool {
        annotations.iter().any(|a| !a.arguments.is_empty())
    }

    fn class_bodies<'db>(
        db: &'db dyn vlie_salsa::Db,
        file_id: FileId,
        class: &ClassItem,
        loc: &ItemLoc,
        out: &mut Vec<FunctionLoc<'db>>,
    ) {
        // The item tree keeps no annotation a component writes without a
        // modifier list, which is how the parser writes every one, so a
        // record with components has the body, empty when they give none.
        if !class.record_components.is_empty() {
            out.push(FunctionLoc::annotations(
                db,
                file_id,
                Some(loc.clone()),
                Annotated::RecordComponents,
            ));
        }
        for (index, member) in class.members.iter().enumerate() {
            if member.is_generated() {
                continue;
            }
            let annotated = match member {
                // A record's implicit members share the record's node, whose
                // components the record's own body holds.
                MemberItem::Method(f) if f.ast_id != class.ast_id => {
                    gives_values(&f.annotations)
                        || f.params.iter().any(|p| gives_values(&p.annotations))
                        || f.has_default_value
                }
                MemberItem::Constructor(c) if c.ast_id != class.ast_id => {
                    gives_values(&c.annotations)
                        || c.params.iter().any(|p| gives_values(&p.annotations))
                }
                MemberItem::Field(f) if f.ast_id != class.ast_id => gives_values(&f.annotations),
                MemberItem::EnumConstant(c) => gives_values(&c.annotations),
                MemberItem::Nested(inner) => gives_values(&inner.annotations),
                _ => false,
            };
            if annotated {
                out.push(FunctionLoc::annotations(
                    db,
                    file_id,
                    Some(loc.clone()),
                    Annotated::Member(index as u32),
                ));
            }
            if let MemberItem::Nested(inner) = member {
                class_bodies(db, file_id, inner, &loc.clone().nested(index as u32), out);
            }
        }
    }

    if file.language(db) != vlie_common::Language::Java {
        return Vec::new();
    }
    let file_id = file.file_id(db);
    let mut out = Vec::new();
    let root = vlie_parser::queries::full_cst(db, file).cst();
    let package_values = root
        .children()
        .filter(|c| c.kind() == vlie_common::SyntaxKind::PACKAGE_DECL)
        .flat_map(|p| p.descendants())
        .any(|n| n.kind() == vlie_common::SyntaxKind::ANNOTATION_ELEM);
    if package_values {
        out.push(FunctionLoc::annotations(
            db,
            file_id,
            None,
            Annotated::Package,
        ));
    }
    let tree = item_tree(db, file);
    for (index, item) in tree.items.iter().enumerate() {
        let Item::Class(class) = item else {
            continue;
        };
        if gives_values(&class.annotations) {
            out.push(FunctionLoc::annotations(
                db,
                file_id,
                None,
                Annotated::Member(index as u32),
            ));
        }
        class_bodies(
            db,
            file_id,
            class,
            &ItemLoc::top_level(index as u32),
            &mut out,
        );
    }
    out
}

/// Whether `func` is the initializer of a field of an anonymous or local
/// class.
fn is_inner_field(db: &dyn vlie_salsa::Db, func: FunctionLoc<'_>) -> bool {
    func.inner_step(db)
        .is_some_and(|step| matches!(step.member, InnerMember::Field(_)))
}

/// The bodies of the members of every anonymous and local class of the Java
/// `file`, at any depth: each class a body declares contributes a body per
/// method and constructor, field and initializer block, and each of those
/// is searched for the classes it declares in turn (REQ-9781).
fn java_inner_bodies<'db>(
    db: &'db dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
) -> Vec<FunctionLoc<'db>> {
    if file.language(db) != vlie_common::Language::Java {
        return Vec::new();
    }
    // Breadth first, so a body's classes come before the classes theirs
    // declare, each in document order. `queue` starts with the item tree's
    // bodies, and every body after them is an inner one.
    let mut queue = member_functions(db, file, MemberBodies::Analysis);
    queue.extend(member_field_initializers(db, file));
    let roots = queue.len();
    let mut next = 0;
    while let Some(&func) = queue.get(next) {
        next += 1;
        let body = function_body(db, func);
        let anonymous =
            (0..body.body.anonymous_classes.len()).map(|i| InnerClass::Anonymous(i as u32));
        let local = (0..body.body.local_classes.len()).map(|i| InnerClass::Local(i as u32));
        for class in anonymous.chain(local) {
            queue.extend(class_member_bodies(db, func, &body.body, class));
        }
    }
    queue.split_off(roots)
}

/// The bodies of the members of `class`, a class `body`, the body of `func`,
/// declares: each method and constructor, field initializer and initializer
/// block, in that order, then a local class's default constructor. An
/// anonymous class's constructor is its creation's selection (JLS 15.9.5.1),
/// which the creating body resolves.
fn class_member_bodies<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
    body: &Body<'db>,
    class: InnerClass,
) -> Vec<FunctionLoc<'db>> {
    let (methods, bodies, default_constructor) = match class {
        InnerClass::Anonymous(i) => match body.anonymous_classes.get(i as usize) {
            Some(c) => (c.methods.len(), &c.bodies, false),
            None => return Vec::new(),
        },
        InnerClass::Local(i) => match body.local_classes.get(i as usize) {
            Some(c) => (c.methods.len(), &c.bodies, has_local_default_constructor(c)),
            None => return Vec::new(),
        },
    };
    (0..methods)
        .map(|i| InnerMember::Method(i as u32))
        .chain((0..bodies.fields.len()).map(|i| InnerMember::Field(i as u32)))
        .chain((0..bodies.initializers.len()).map(|i| InnerMember::Initializer(i as u32)))
        .chain(default_constructor.then_some(InnerMember::DefaultConstructor))
        .map(|member| func.child(db, InnerStep { class, member }))
        .collect()
}

/// Whether the local class `class` has the default constructor JLS 8.8.9
/// gives a class that declares none: a class, not an interface, an enum or a
/// record, as [`vlie_def::extensions::has_default_constructor`] decides for a
/// member class.
pub(crate) fn has_local_default_constructor(class: &LocalClassInfo) -> bool {
    class.declaration_site.kind == vlie_common::SyntaxKind::CLASS_DECL
        && !class
            .methods
            .iter()
            .any(|m| m.cst_ptr.kind == vlie_common::SyntaxKind::CONSTRUCTOR_DECL)
}

/// Every body inside `class`, a class the body of `func` declares: the
/// bodies of its members and, at any depth, of the members of the classes
/// those declare. A local of `func` that any of them names is one `class`
/// captures (JLS 8.1.3).
pub fn inner_class_bodies<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
    class: InnerClass,
) -> Vec<FunctionLoc<'db>> {
    let body = function_body(db, func);
    let mut out = class_member_bodies(db, func, &body.body, class);
    let mut next = 0;
    while let Some(&member) = out.get(next) {
        next += 1;
        let member_body = function_body(db, member);
        let anonymous =
            (0..member_body.body.anonymous_classes.len()).map(|i| InnerClass::Anonymous(i as u32));
        let local = (0..member_body.body.local_classes.len()).map(|i| InnerClass::Local(i as u32));
        let nested: Vec<_> = anonymous
            .chain(local)
            .flat_map(|inner| class_member_bodies(db, member, &member_body.body, inner))
            .collect();
        out.extend(nested);
    }
    out
}

/// The field initializers and enum constant creations of the classes the
/// item tree of the Java `file` declares, at any depth.
fn member_field_initializers<'db>(
    db: &'db dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
) -> Vec<FunctionLoc<'db>> {
    use vlie_def::{ClassItem, Item, MemberItem, queries::item_tree};

    fn class_fields<'db>(
        db: &'db dyn vlie_salsa::Db,
        file_id: vlie_salsa::FileId,
        cls: &ClassItem,
        loc: &ItemLoc,
        out: &mut Vec<FunctionLoc<'db>>,
    ) {
        for (member_idx, member) in cls.members.iter().enumerate() {
            match member {
                MemberItem::Field(_) | MemberItem::EnumConstant(_) => {
                    out.push(FunctionLoc::of_member(
                        db,
                        file_id,
                        loc.clone(),
                        member_idx as u32,
                    ));
                }
                MemberItem::Nested(inner) => {
                    class_fields(
                        db,
                        file_id,
                        inner,
                        &loc.clone().nested(member_idx as u32),
                        out,
                    );
                }
                _ => {}
            }
        }
    }

    if file.language(db) != vlie_common::Language::Java {
        return Vec::new();
    }
    let tree = item_tree(db, file);
    let file_id = file.file_id(db);
    let mut out = Vec::new();
    for (top_idx, item) in tree.items.iter().enumerate() {
        if let Item::Class(cls) = item {
            class_fields(
                db,
                file_id,
                cls,
                &ItemLoc::top_level(top_idx as u32),
                &mut out,
            );
        }
    }
    out
}

/// Enumerate the function-like declarations of `file` as [`FunctionLoc`]s, ready
/// for [`function_body`] / inference / flow analysis.
///
/// Covers top-level functions and the methods, constructors, and initializer
/// blocks of top-level classes — all class-kinds, since [`vlie_def::Item::Class`]
/// backs classes, interfaces, enums, records, annotation types, and Kotlin
/// objects. In a Java file it also covers nested member classes, default
/// constructors, and the bodies of anonymous and local classes at any depth
/// (REQ-9781); Kotlin nested classes are enumerated by [`all_file_functions`].
/// Field initializers are enumerated by [`file_field_initializers`].
pub fn file_functions<'db>(
    db: &'db dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
) -> Vec<FunctionLoc<'db>> {
    let mut out = member_functions(db, file, MemberBodies::Analysis);
    out.extend(
        java_inner_bodies(db, file)
            .into_iter()
            .filter(|func| !is_inner_field(db, *func)),
    );
    out
}

#[derive(Clone, Copy)]
enum MemberBodies {
    Declared,
    Analysis,
}

/// Shared walker for [`file_functions`] and [`all_file_functions`].
/// Analysis includes nested classes and default constructors for Java;
/// declared listing walks nested classes for both languages without
/// synthesizing default constructors.
fn member_functions<'db>(
    db: &'db dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
    bodies: MemberBodies,
) -> Vec<FunctionLoc<'db>> {
    use vlie_def::{ClassItem, Item, MemberItem, queries::item_tree};

    fn class_functions<'db>(
        db: &'db dyn vlie_salsa::Db,
        file: vlie_salsa::SourceFile,
        cls: &ClassItem,
        loc: ItemLoc,
        include_nested: bool,
        include_defaults: bool,
        out: &mut Vec<FunctionLoc<'db>>,
    ) {
        let file_id = file.file_id(db);
        for (member_idx, member) in cls.members.iter().enumerate() {
            if member.is_generated() {
                continue;
            }
            match member {
                // An initializer block is a body of its own, which javac
                // attributes and checks like a method's (JLS 8.6, 8.7).
                MemberItem::Method(_) | MemberItem::Constructor(_) | MemberItem::Initializer(_) => {
                    out.push(FunctionLoc::of_member(
                        db,
                        file_id,
                        loc.clone(),
                        member_idx as u32,
                    ));
                }
                MemberItem::Nested(inner) if include_nested => {
                    let inner_loc = loc.clone().nested(member_idx as u32);
                    class_functions(
                        db,
                        file,
                        inner,
                        inner_loc,
                        include_nested,
                        include_defaults,
                        out,
                    );
                }
                _ => {}
            }
        }
        // A Java class that declares no constructor has a default one, a
        // body of its own that calls `super()` (JLS 8.8.9).
        if include_defaults && vlie_def::extensions::has_default_constructor(db, file, &loc) {
            out.push(FunctionLoc::new(
                db,
                file_id,
                Some(loc),
                BodyOwner::DefaultConstructor,
                None,
            ));
        }
    }

    let tree = item_tree(db, file);
    let file_id = file.file_id(db);
    let is_java = file.language(db) == vlie_common::Language::Java;
    let (include_nested, include_defaults) = match bodies {
        MemberBodies::Analysis => (is_java, is_java),
        MemberBodies::Declared => (true, false),
    };
    let mut out = Vec::new();
    for (top_idx, item) in tree.items.iter().enumerate() {
        match item {
            Item::Class(cls) => {
                class_functions(
                    db,
                    file,
                    cls,
                    ItemLoc::top_level(top_idx as u32),
                    include_nested,
                    include_defaults,
                    &mut out,
                );
            }
            Item::Function(_) => {
                out.push(FunctionLoc::of_member(
                    db,
                    file_id,
                    ItemLoc::top_level(top_idx as u32),
                    0,
                ));
            }
            _ => {}
        }
    }
    out
}

/// Every function-like declaration of `file`, nested classes' members
/// included, as [`FunctionLoc`]s.
///
/// Unlike [`file_functions`], this lists only explicit item-tree declarations.
pub fn all_file_functions<'db>(
    db: &'db dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
) -> Vec<FunctionLoc<'db>> {
    member_functions(db, file, MemberBodies::Declared)
}

/// Validate HIR arena consistency: every `ExprId`/`PatId`/`StmtId`/`BindingId`/`LabelId`
/// referenced from any node must resolve within the corresponding arena, and every
/// `Expr::SafeCall::call` must be an `Expr::Call` or `Expr::FieldAccess`.
///
/// Intended for `cargo xtask corpus check` — not called in the real engine.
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
                    && !matches!(
                        body.exprs[*call],
                        Expr::Call { .. } | Expr::FieldAccess { .. }
                    )
                {
                    violations.push(format!(
                        "{ctx}: SafeCall target {call:?} must be Call or FieldAccess"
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
            Expr::Loop { body: b, label } => {
                check_expr!(*b, ctx);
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
                param_defaults,
                ..
            } => {
                for &p in params.iter() {
                    check_pat!(p, ctx);
                }
                for &default in param_defaults.iter().flatten() {
                    check_expr!(default, ctx);
                }
                check_expr!(*b, ctx);
            }
            Expr::Try {
                body: b,
                catches,
                finally,
            } => {
                check_expr!(*b, ctx);
                for c in catches.iter() {
                    check_binding!(c.binding, ctx);
                    check_expr!(c.body, ctx);
                }
                if let Some(f) = finally {
                    check_expr!(*f, ctx);
                }
            }
            Expr::Annotated { expr: e, .. } => check_expr!(*e, ctx),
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
    body_sites::set_lru_capacity(db, cap);
    decl_name_ranges::set_lru_capacity(db, cap);
}

#[cfg(test)]
mod tests;
