// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Owned HIR arenas, scopes, source maps, and lowering context.
//!
//! HIR core data model — [`Body`], [`Expr`], [`Pat`], [`Stmt`] arenas,
//! [`DefId`], [`FunctionLoc`], [`BodySourceMap`], [`BodyScopes`],
//! [`BodySites`], and shared lowering context for the Vlie platform.

pub mod binding;
pub mod call_labels;
pub mod counters;
pub mod def_id;
pub mod expr;
pub mod function_loc;
pub mod lower;
pub mod narrowing;
pub mod pat;
pub mod scope_index;
pub mod scopes;
pub mod sites;
pub mod source_map;
pub mod sparse;
pub mod stmt;
pub mod validate;
pub mod walk;

pub use binding::{AnnotationRef, Binding, CatchClause, Label, MatchArm};
pub use call_labels::ReturnScope;
pub use def_id::{DefId, DefKind, MemberId};
pub use expr::{
    BinaryOp, ClassRefTarget, Expr, ForEachOp, FunctionSignature, Literal, LiteralKind,
    MISSING_NAME, Path, UnaryOp,
};
pub use function_loc::{
    Annotated, BodyOwner, FunctionLoc, InnerClass, InnerMember, InnerMethodResolver, InnerStep,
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

pub use vlie_core::FileId;
pub use vlie_declaration_types::ItemLoc;
pub use vlie_item_tree::{PackageName, TypeRef};

use la_arena::{Arena, ArenaMap};
use std::sync::Arc;
use text_size::TextSize;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, TypeId};

/// Arena index of an [`Expr`] within a [`Body`].
pub type ExprId<'db> = la_arena::Idx<Expr<'db>>;
/// Arena index of a [`Pat`] within a [`Body`].
pub type PatId<'db> = la_arena::Idx<Pat<'db>>;
/// Arena index of a [`Stmt`] within a [`Body`].
pub type StmtId<'db> = la_arena::Idx<Stmt<'db>>;
/// Arena index of a [`Binding`] within a [`Body`].
pub type BindingId<'db> = la_arena::Idx<Binding<'db>>;
/// Arena index of a [`Label`] within a [`Body`].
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

    /// Iterates over the expression ids stored in this set in sorted order.
    pub fn iter(&self) -> impl Iterator<Item = ExprId<'db>> + '_ {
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

/// Arena-based lowered body of a function, initializer, accessor, or script.
#[derive(Clone, Default, PartialEq)]
pub struct Body<'db> {
    /// Lowered expression arena.
    pub exprs: Arena<Expr<'db>>,
    /// Lowered pattern arena.
    pub pats: Arena<Pat<'db>>,
    /// Lowered statement arena.
    pub stmts: Arena<Stmt<'db>>,
    /// Lowered binding arena.
    pub bindings: Arena<Binding<'db>>,
    /// Lowered label arena.
    pub labels: Arena<Label>,
    /// Parameter patterns in declaration order.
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
    pub for_update_exprs: ExprSet<'db>,
    /// `ExprId`s of the synthetic `if (!cond) break` tests that `while`,
    /// `do`/`while` and basic `for` desugar their condition into.
    pub loop_condition_tests: ExprSet<'db>,
    /// The expression of every Java expression statement (JLS 14.8), the
    /// items of a basic `for`'s init and update lists included.
    pub statement_exprs: ExprSet<'db>,
    /// Integer literal expressions whose source text exceeded the signed
    /// (`Long.MAX_VALUE`) or unsigned (`ULong.MAX_VALUE`) range.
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
    Method {
        /// Positional argument expressions.
        args: &'a [ExprId<'db>],
    },
    /// `x?.(f)(a)`: a call named `invoke` on the value `function`. Its first
    /// argument `receiver` is an [`Expr::NotNullAssert`] of `x`, and `args`
    /// holds the others.
    Invoke {
        /// Functional receiver expression.
        function: ExprId<'db>,
        /// Not-null-asserted safe-call receiver expression.
        receiver: ExprId<'db>,
        /// Remaining invoke arguments.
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

    /// Whether a switch or when pattern covers its selector without a type
    /// decision. A default merged into an `Or` of case labels is irrefutable.
    pub fn pattern_is_irrefutable(&self, pat: PatId<'db>) -> bool {
        if (pat.into_raw().into_u32() as usize) >= self.pats.len() {
            return false;
        }
        match &self.pats[pat] {
            Pat::Wild | Pat::Bind { subpat: None, .. } => return true,
            Pat::Or(_) => {}
            _ => return false,
        }
        let mut pending = vec![pat];
        let mut visited = rustc_hash::FxHashSet::default();
        while let Some(pat) = pending.pop() {
            if (pat.into_raw().into_u32() as usize) >= self.pats.len() || !visited.insert(pat) {
                continue;
            }
            match &self.pats[pat] {
                Pat::Wild | Pat::Bind { subpat: None, .. } => return true,
                Pat::Or(parts) => pending.extend(parts.iter().copied()),
                _ => {}
            }
        }
        false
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
/// anonymous class or object literal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnonMethodInfo {
    /// Simple name (e.g. `"run"`).
    pub name: smol_str::SmolStr,
    /// Points to the method declaration node (`METHOD_DECL` / `KT_FUN_DECL`).
    pub cst_ptr: CstPtr,
    /// Whether this Kotlin function uses an `= expr` expression body.
    pub has_expression_body: bool,
}

impl AnonMethodInfo {
    /// Whether it is a constructor, Java's or a Kotlin secondary one.
    pub fn is_constructor(&self) -> bool {
        matches!(
            self.cst_ptr.kind,
            vlie_syntax_kind::SyntaxKind::CONSTRUCTOR_DECL
                | vlie_syntax_kind::SyntaxKind::KT_SECONDARY_CONSTRUCTOR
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
    pub class_init: Box<[rowan::TextRange]>,
    /// The range of each annotation whose values are in the one body
    /// [`InnerMember::Annotations`] names. Empty when there is none.
    pub annotations: Box<[rowan::TextRange]>,
}

impl InnerBodies {
    /// Shifts all stored syntax ranges to be relative to `base`.
    pub fn make_relative(&mut self, base: rowan::TextSize) {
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

/// Lowering-time record of a named local class declared inside a method body.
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
    /// a member type of the entry at index `i`.
    pub parent_local_index: Option<u32>,
    /// `Some(i)` for a member type of the anonymous class at index `i` of
    /// the same body's `anonymous_classes`, `None` otherwise.
    pub parent_anonymous_index: Option<u32>,
    /// The class's own declared type parameters, in declaration order.
    pub type_params: Box<[vlie_item_tree::TypeParam]>,
    /// `extends` clause, for a local `class` only.
    pub superclass: Option<TypeRef>,
    /// `implements` clause (plus, for a local `interface`, its own `extends`
    /// list).
    pub interfaces: Box<[TypeRef]>,
    /// Which kind of class it declares.
    pub kind: vlie_item_tree::ClassKind,
}

/// Lowering-time record of one anonymous class or object-literal expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnonymousClassInfo {
    /// Primary supertype written on the creation expression.
    pub base_type: TypeRef,
    /// Additional supertypes listed on a Kotlin object expression.
    pub other_supertypes: Box<[TypeRef]>,
    /// Whether a Java creation writes `base_type`'s arguments as a diamond.
    pub diamond: bool,
    /// Whether a Java creation is qualified (`outer.new Inner() {}`).
    pub qualified: bool,
    /// CST pointer to the creation expression or enum constant.
    pub declaration_site: Option<CstPtr>,
    /// Methods and constructors declared in document order inside the body.
    pub methods: Box<[AnonMethodInfo]>,
    /// The field initializers and initializer blocks of the class body.
    pub bodies: InnerBodies,
}

impl AnonymousClassInfo {
    /// Whether this is the class body of an enum constant, which extends the
    /// constant's own enum (JLS 8.9.1), or of a Kotlin enum entry, which does
    /// too.
    pub fn is_enum_constant_body(&self) -> bool {
        self.declaration_site.as_ref().is_some_and(|site| {
            matches!(
                site.kind,
                vlie_syntax_kind::SyntaxKind::ENUM_CONSTANT
                    | vlie_syntax_kind::SyntaxKind::KT_ENUM_ENTRY
            )
        })
    }
}

/// Lowered HIR [`Body`] paired with its [`BodySourceMap`] and [`BodyScopes`].
#[derive(Clone, PartialEq)]
pub struct BodyWithSourceMap<'db> {
    /// Lowered HIR body.
    pub body: Body<'db>,
    /// Bidirectional CST ↔ HIR source map.
    pub source_map: BodySourceMap<'db>,
    /// Scope tree built during lowering.
    pub scopes: BodyScopes<'db>,
}

impl BodyWithSourceMap<'_> {
    /// Shifts all stored source-map and inner-class syntax pointers to be
    /// relative to `base`.
    pub fn make_relative(&mut self, base: rowan::TextSize) {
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

/// A lowered body whose ids no query of its function shares, with the
/// syntax sites that inference reads of it. Its ranges are those of the tree
/// it was lowered from.
#[derive(Clone)]
pub struct DetachedBody<'db> {
    /// The body, its source map and its scopes.
    pub body: Arc<BodyWithSourceMap<'db>>,
    /// The sites of that body.
    pub sites: Arc<BodySites<'db>>,
}

/// The `TypeId` of the anonymous class at `anon_index` in the body of
/// `func`, the one identity every producer of a `DeclOrigin::Anonymous` id
/// shares.
pub fn anonymous_class_type_id<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    anon_index: u32,
) -> TypeId<'db> {
    let item_loc = func.item_loc(db);
    TypeId::new(
        db,
        DeclOrigin::Anonymous {
            file: func.file(db),
            top_level: item_loc.map(|loc| loc.top_level),
            nesting: item_loc.map(|loc| loc.nesting.clone()).unwrap_or_default(),
            owner: func.owner(db),
            inner: func.inner(db).into(),
            anon_index,
        },
        vlie_salsa::FqName::empty(),
    )
}

/// `node` and its ancestors that lie in the body at `body_base`, innermost
/// first. A search outward for a range a body's site records ends here:
/// what starts before the body belongs to an outer one, and a site never
/// holds it.
pub fn ancestors_in_body(
    node: &SyntaxNode,
    body_base: TextSize,
) -> impl Iterator<Item = SyntaxNode> {
    node.ancestors()
        .take_while(move |ancestor| ancestor.text_range().start() >= body_base)
}

/// Finds the lambda expression beneath any HIR annotation wrappers.
pub fn unwrap_annotated_lambda<'db>(
    body: &Body<'db>,
    mut expr: ExprId<'db>,
) -> Option<ExprId<'db>> {
    while let Expr::Annotated { expr: inner, .. } = &body.exprs[expr] {
        expr = *inner;
    }
    matches!(body.exprs[expr], Expr::Lambda { .. }).then_some(expr)
}
