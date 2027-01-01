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

#[cfg(test)]
use vlie_test_support as _;

mod binding;
mod bodies;
mod call_labels;
mod contracts;
pub mod counters;
mod def_id;
mod expr;
pub mod flow;
mod function_loc;
mod inference;
mod java_body_class_signature;
mod local_anon_lookup;
mod lower;
mod narrowing;
pub use java_body_class_signature::{
    BodyClassSignaturePlace, BodyClassSignatureType, java_body_class_signatures,
};
pub use local_anon_lookup::{
    anonymous_class_type_id, class_type_params, declaring_body, inner_class_type_id,
    inner_member_function, inner_method_member, inner_method_owner_class, inner_method_type_params,
    is_inner_body_class, is_local_or_anonymous, local_class_item, local_class_type_id,
    local_or_anon_declared_methods, local_or_anon_member_field, local_or_anon_member_method,
    local_or_anon_member_type, local_or_anon_members, local_or_anon_methods,
    method_type_param_owner, method_type_param_owner_in_view,
};
pub use lower::{DetachedBody, lower_detached_java_expression, lower_detached_kotlin_function};
pub use lower::{
    FieldInit, FieldInitBody, JavaFieldInitLowering, anonymous_method_item, declaring_function,
    function_declaration_node, inner_field_item, inner_member_item, inner_method_info,
    inner_property_item, is_default_constructor, is_enum_constant, is_initializer,
    is_static_inner_member, lower_kotlin_default,
};
mod pat;
mod scope_index;
mod scopes;
mod sites;
mod source_map;
mod sparse;
mod stmt;
mod validate;
mod walk;

pub use binding::{AnnotationRef, Binding, CatchClause, Label, MatchArm};
pub use bodies::{
    annotation_sites, body_base_offset, body_offset_in_ancestor, body_syntax,
    class_init_property_values, declared_bodies, file_annotation_bodies, file_field_initializers,
    file_functions, inner_class_bodies,
};
pub use call_labels::ReturnScope;
pub use contracts::{file_contracts, function_contract};
pub use def_id::{DefId, DefKind, MemberId};
pub use expr::{
    BinaryOp, ClassRefTarget, Expr, ForEachOp, FunctionSignature, Literal, LiteralKind,
    MISSING_NAME, Path, UnaryOp,
};
pub use function_loc::{Annotated, BodyOwner, FunctionLoc, InnerClass, InnerMember, InnerStep};
pub use inference::{
    CapturedIt, ClassImplicitParams, CompoundAssignOperator, ExprTypeMap, ImplicitParam,
    ImplicitReturnRead, InferenceExtras, InferenceResult, InitializerFlow, LambdaReceiverEntry,
    LoopJump, NonLocalLoopJump, SchemaColumnSource, SchemaSources, SolvedTypeArgs, TypeName,
    TypeRefSource, TypedFlow,
};
pub use narrowing::{
    Facts, NarrowRoot, NarrowTarget, Narrowing, PropertyReceiver, ValueAliases, WhenCase,
};
pub use pat::Pat;
pub use scopes::{
    BodyScopes, ImplicitReceiver, ImplicitReceiverKind, IntroductionRule, PatternIntroduction,
    ScopeData, ScopeIdx, ScopeKind,
};
pub use sites::{
    BodySites, CaseLabelRange, CaseLabelSite, CatchSite, CreationSite, ExplicitTypeArgument,
    IMPLICIT_PARAMETER, ImplicitVariable, IntersectionCastSite, JavaSites, JavacSite, KotlinSites,
    LocalClassScope, LocalClassSite, MethodRefSite, ParameterlessLambda, SafeVarargsParameter,
    SwitchCaseSite,
};
pub use source_map::{
    BodySourceMap, ConventionSite, ConventionSiteKind, CstPtr, ResourceClose, diagnostic_at,
    range_in_body,
};
pub use sparse::{SparseKey, SparseMap, SparseSet};
pub use stmt::Stmt;
pub use validate::validate_body;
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

    pub(crate) fn iter(&self) -> impl Iterator<Item = ExprId<'db>> + '_ {
        self.0.iter().copied()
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
    /// Typed Kotlin context parameters, supplied by context rather than
    /// the positional argument list.
    pub context_params: Box<[(PatId<'db>, TypeRef)]>,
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
    /// Integer literal expressions whose source text exceeded the signed
    /// (`Long.MAX_VALUE`) or unsigned (`ULong.MAX_VALUE`) range. Their HIR
    /// `LiteralKind` value stays saturated so downstream checks never read
    /// them as zero or `IntLiteral`, while constant evaluation rejects them.
    pub overflowing_literals: ExprSet<'db>,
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
        let name_of = |binding: BindingId<'db>| {
            let in_range = (binding.into_raw().into_u32() as usize) < self.bindings.len();
            in_range.then(|| self.bindings[binding].name.as_str())
        };
        let at = self
            .properties
            .partition_point(|&b| name_of(b).is_some_and(|n| n < name));
        let &binding = self.properties.get(at)?;
        (name_of(binding) == Some(name)).then_some(binding)
    }

    /// Whether `binding` is one of the member properties this body
    /// initializes.
    pub fn is_property(&self, binding: BindingId<'db>) -> bool {
        if (binding.into_raw().into_u32() as usize) >= self.bindings.len() {
            return false;
        }
        let key = |b: BindingId<'db>| {
            let in_range = (b.into_raw().into_u32() as usize) < self.bindings.len();
            in_range.then(|| (self.bindings[b].name.as_str(), b))
        };
        let Some(wanted) = key(binding) else {
            return false;
        };
        self.properties
            .binary_search_by(|&b| key(b).cmp(&Some(wanted)))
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
    pub(crate) getter: Option<rowan::TextRange>,
    /// The range of its setter with a body.
    pub(crate) setter: Option<rowan::TextRange>,
}

impl InnerPropertyInfo {
    /// Whether the property implements a getter of its own.
    pub fn has_getter(&self) -> bool {
        self.getter.is_some()
    }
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
    pub(crate) class_init: Box<[rowan::TextRange]>,
    /// The range of each annotation whose values are in the one body
    /// [`InnerMember::Annotations`] names. Empty when there is none.
    pub(crate) annotations: Box<[rowan::TextRange]>,
}

impl InnerBodies {
    fn make_relative(&mut self, base: rowan::TextSize) {
        for field in &mut self.fields {
            field.cst_ptr.make_relative(base);
        }
        for ptr in &mut self.initializers {
            ptr.make_relative(base);
        }
        for property in &mut self.properties {
            property.cst_ptr.make_relative(base);
            if let Some(range) = &mut property.getter {
                *range -= base;
            }
            if let Some(range) = &mut property.setter {
                *range -= base;
            }
        }
        for range in &mut self.class_init {
            *range -= base;
        }
        for range in &mut self.annotations {
            *range -= base;
        }
    }

    /// Each body of a class with these bodies and `methods`, but a default
    /// constructor, with the range of the source it is lowered from: the
    /// methods and constructors, the field initializers, the initializer
    /// blocks, each part of a Kotlin class's initialization, the accessors,
    /// then the annotations on the declarations that are none of these.
    pub fn sites_at(
        &self,
        methods: &[AnonMethodInfo],
        body_base: rowan::TextSize,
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
            .map(move |(member, range)| (member, source_map::to_file_range(range, body_base)))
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

impl BodyWithSourceMap<'_> {
    pub(crate) fn make_relative(&mut self, base: rowan::TextSize) {
        if base == rowan::TextSize::default() {
            return;
        }
        self.source_map.make_relative(base);
        for class in &mut self.body.local_classes {
            class.declaration_site.make_relative(base);
            for method in &mut class.methods {
                method.cst_ptr.make_relative(base);
            }
            class.bodies.make_relative(base);
        }
        for class in &mut self.body.anonymous_classes {
            if let Some(ptr) = &mut class.declaration_site {
                ptr.make_relative(base);
            }
            for method in &mut class.methods {
                method.cst_ptr.make_relative(base);
            }
            class.bodies.make_relative(base);
        }
    }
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

/// Size this crate's memo capacities for `budget`.
pub fn set_memo_capacity(db: &mut dyn vlie_salsa::Db, budget: vlie_common::MemoBudget) {
    let Some(cap) = budget.capacity(128, 8) else {
        return;
    };
    function_body::set_lru_capacity(db, cap);
    contracts::set_memo_capacity(db, cap);
    body_sites::set_lru_capacity(db, cap);
    flow::set_memo_capacity(db, cap);
    decl_name_ranges::set_lru_capacity(db, cap);
    bodies::set_memo_capacity(db, cap);
}

#[cfg(test)]
mod tests;
