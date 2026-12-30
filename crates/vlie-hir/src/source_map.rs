// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! HIR source map for bidirectional CST <-> HIR mapping.

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use text_size::{TextRange, TextSize};
use vlie_common::{Diagnostic, SyntaxKind};
use vlie_def::Annotation;

use crate::{BindingId, ExprId, PatId, StmtId};

/// Source that calls a Kotlin convention function without writing its name:
/// the `by` of a delegated property, the iterable of a `for` loop, the entry
/// of a destructuring declaration, or the callee of a call of a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConventionSite<'db> {
    /// The expression inference resolves to the function.
    pub expr: ExprId<'db>,
    /// The source that calls it.
    pub range: TextRange,
    /// Which of the functions inference records for [`Self::expr`] the
    /// source stands for.
    pub kind: ConventionSiteKind,
}

/// Which of the functions its expression calls a [`ConventionSite`] stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConventionSiteKind {
    /// The delegate accessor operators of a delegate expression.
    Delegate,
    /// The `invoke` of a call whose callee name is a value's.
    ValueCall,
    /// The function of a call source writes no name for, which lowering
    /// names.
    Unnamed,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub struct CstPtr {
    pub range: TextRange,
    pub kind: SyntaxKind,
}

impl CstPtr {
    pub fn new(range: TextRange, kind: SyntaxKind) -> Self {
        Self { range, kind }
    }

    /// Find the node this pointer designates under `root`, descending by range.
    ///
    /// The obvious implementation — `root.descendants().find(...)` — is a
    /// preorder walk of the whole file, and rowan materializes a red node for
    /// every node it steps over. Measured on vavr that averaged 5,262
    /// allocations per lookup and 30.9% of a whole `vlie check` run.
    ///
    /// Descending by range is `O(depth)` instead: at each level rowan binary-
    /// searches the green children for the one containing `range`, and every
    /// node whose range equals this pointer's necessarily contains it, so it
    /// lies on this path. Nodes are visited outermost-first, exactly as preorder
    /// visited them, which is what makes the `kind` tie-break pick the same node
    /// out of a same-range wrapper chain.
    pub fn to_node(&self, root: &vlie_parser::SyntaxNode) -> Option<vlie_parser::SyntaxNode> {
        std::iter::successors(Some(root.clone()), |node| {
            node.child_or_token_at_range(self.range)?.into_node()
        })
        .find(|n| n.text_range() == self.range && n.kind() == self.kind)
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BodySourceMap<'db> {
    pub expr_map: FxHashMap<CstPtr, ExprId<'db>>,
    pub expr_map_back: la_arena::ArenaMap<ExprId<'db>, Option<CstPtr>>,
    pub pat_map: FxHashMap<CstPtr, PatId<'db>>,
    pub pat_map_back: la_arena::ArenaMap<PatId<'db>, Option<CstPtr>>,
    pub stmt_map: FxHashMap<CstPtr, StmtId<'db>>,
    pub stmt_map_back: la_arena::ArenaMap<StmtId<'db>, Option<CstPtr>>,
    pub binding_map: FxHashMap<CstPtr, BindingId<'db>>,
    pub binding_map_back: la_arena::ArenaMap<BindingId<'db>, Option<CstPtr>>,
    /// The identifier naming each binding written in source, which
    /// [`Self::binding_name_range`] reads. A binding's pointer in
    /// `binding_map_back` designates whatever node declares it, a declarator,
    /// a parameter, a pattern or the name itself, so it doesn't locate the
    /// name.
    pub binding_names: la_arena::ArenaMap<BindingId<'db>, TextRange>,
    /// Name of the untyped property whose initializer or getter this body types.
    pub implicit_property_name: Option<TextRange>,
    /// Where the return type of the Kotlin function this body is would be
    /// written, the end of its parameter list, when it has an expression body
    /// and writes none.
    pub implicit_return_anchor: Option<rowan::TextSize>,
    /// Diagnostics emitted during body lowering, using the unified diagnostic type.
    pub diagnostics: Vec<Diagnostic>,
    /// Unresolved jump labels from Kotlin non-local returns / labeled jumps where the
    /// label name refers to an enclosing inline call site (`return@forEach`) rather than
    /// an explicit `label@ { }` marker in scope.
    ///
    /// Keyed by the `ExprId` of the `Return`/`Break`/`Continue` expression; value is the
    /// label name. Type inference / name resolution reads this map to resolve these against
    /// the inline function boundary. HIR consumers that process jump expressions should
    /// check this map when `target`/`label` is `None` to see if a resolution is pending.
    pub unresolved_jump_labels: FxHashMap<ExprId<'db>, SmolStr>,
    /// Kotlin `Expr::Call` nodes whose last argument was written as a trailing lambda
    /// outside parentheses (`f { ... }`, `f(a) { ... }`).
    pub trailing_lambda_calls: FxHashSet<ExprId<'db>>,
    /// Kotlin `Expr::Lambda` nodes that a `fun` in a body lowers to, whose
    /// result is a value, unlike the last statement of a lambda literal.
    pub local_funs: FxHashSet<ExprId<'db>>,
    /// Kotlin `Expr::Lambda` nodes of a `fun` written with an expression body
    /// and no return type, whose type the body gives it, each with the end of
    /// its parameter list, where that type would be written.
    pub implicit_return_funs: FxHashMap<ExprId<'db>, Option<rowan::TextSize>>,
    /// Where the `{` of each Kotlin block written with braces stands, keyed by
    /// its `Expr::Block`, whose own range starts at the node's leading trivia.
    /// A lambda literal's body is written without a block of its own.
    pub block_braces: FxHashMap<ExprId<'db>, rowan::TextSize>,
    /// Where a diagnostic on a synthetic expression is reported, for one that
    /// stands for source text another expression owns: an enhanced `for`'s
    /// `next()` call reports at the iterable, and the call or access inside
    /// an `Expr::SafeCall` at the whole safe call. The expression stays
    /// synthetic in `expr_map_back`.
    pub report_sites: FxHashMap<ExprId<'db>, CstPtr>,
    /// Where source calls a Kotlin convention function without writing its
    /// name, in lowering order.
    pub convention_sites: Vec<ConventionSite<'db>>,
    /// The `catch` keyword of each Java catch clause, keyed by the clause's
    /// parameter, where javac reports a diagnostic about the whole clause.
    pub catch_keywords: FxHashMap<BindingId<'db>, TextRange>,
    /// The keyword that opens a Java statement a diagnostic is reported at,
    /// such as `synchronized`, keyed by the statement's expression, and the
    /// `case` or `default` that opens a colon-form switch group, keyed by the
    /// group's body. Also the `when` of each Kotlin `when`, keyed by its
    /// `Expr::Match`, whose node starts at its leading trivia.
    pub statement_keywords: FxHashMap<ExprId<'db>, TextRange>,
    /// The first label of the case that holds a Java colon-form group's
    /// statements, keyed by the group's body, when that label is a pattern
    /// and it or the case's guard declares a pattern variable, with whether
    /// the case directly follows a case that has no statements. javac
    /// reports a pattern control falls into there (JLS 14.11.1).
    pub binding_pattern_heads: FxHashMap<ExprId<'db>, (TextRange, bool)>,
    /// The identifier naming the member of a Java method call or field
    /// access, or what a Kotlin call, access, or callable reference selects,
    /// keyed by the expression.
    pub member_names: FxHashMap<ExprId<'db>, TextRange>,
    /// Each name two operands of one Java `&&`, `||` or `?:` both introduce
    /// a pattern variable of where neither sees the other's, at the
    /// operator, which JLS 6.3.1 makes an error. A pattern variable declared
    /// where another of its name is in scope is read from the scopes instead.
    pub conflicting_pattern_variables: Vec<(TextRange, SmolStr)>,
    /// Where javac reports a diagnostic about a whole Java invocation: the
    /// `(` that opens a method call's argument list, or the `new` keyword
    /// of a class instance creation, keyed by the call or creation.
    pub invocation_sites: FxHashMap<ExprId<'db>, TextRange>,
    /// Where javac reports a diagnostic about the value of a Java selection
    /// whose first token isn't its position: the `.` before the selected
    /// name of a field access, or the `[` of an array access, keyed by the
    /// access.
    pub selection_sites: FxHashMap<ExprId<'db>, TextRange>,
    /// The `.` before the method name of a qualified Java method call, keyed
    /// by the call: javac's tree of `o.m()` selects `m` from `o` there, and
    /// reports a diagnostic about the selected method at it.
    pub method_selection_sites: FxHashMap<ExprId<'db>, TextRange>,
    /// The implicit `close()` call a Java try-with-resources makes on each
    /// of its resources, keyed by the call, with the resource it closes
    /// (ADR-0534). The call reports at the resource, through
    /// `report_sites`; nothing else tells it from a `close()` written in
    /// source.
    pub resource_closes: FxHashMap<ExprId<'db>, ResourceClose<'db>>,
    /// Each Java expression written in parentheses, which the body model
    /// lowers to the expression itself, with the range of its outermost
    /// parenthesized form: `(Integer).toString(1)` keeps the fact that
    /// `Integer` stood in parentheses, which javac's `Attr.visitParens`
    /// rejects for a type or a package.
    pub parenthesized: FxHashMap<ExprId<'db>, TextRange>,
    /// The annotations before each sized dimension of a Java array creation,
    /// `@A` in `new int @A [3]` (JLS 9.7.4), keyed by the creation, for one
    /// that writes some. The creation has an expression for such a dimension
    /// and no type to hold them. An unsized one's stay on its element type.
    pub dimension_annotations: FxHashMap<ExprId<'db>, Box<[Box<[Annotation]>]>>,
    /// Names that may capture locals in code outside the body's graphs.
    /// These include anonymous and local class members, object literals,
    /// and Kotlin local function parameter defaults.
    pub unlowered_capture_names: FxHashSet<SmolStr>,
}

/// The syntax of one body the inference walk reads, recorded from the tree
/// apart from the body so that a reader of the body alone pays nothing for
/// it (ADR-0862). The `body_sites` query computes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BodySites<'db> {
    /// The sites the inference walk reports a Java diagnostic at.
    pub java: JavaSites<'db>,
    /// The sites the inference walk reads from Kotlin syntax.
    pub kotlin: KotlinSites<'db>,
}

impl BodySites<'_> {
    /// The scope of the local class at `index` in `Body::local_classes`.
    pub fn local_class_scope(&self, index: usize) -> Option<LocalClassScope> {
        if let Some(scope) = self.kotlin.local_classes.get(index) {
            return *scope;
        }
        let site = self.java.local_classes.get(index)?.as_ref()?;
        Some(LocalClassScope {
            declared: site.declared,
            block: site.block?,
        })
    }
}

/// Where javac reports a diagnostic about a construct: the construct's range
/// without its surrounding trivia, and the offset javac's tree puts it at.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct JavacSite {
    /// The construct's range, its leading and trailing trivia left out.
    pub range: TextRange,
    /// Where javac's tree for the construct stands.
    pub at: TextSize,
}

/// The syntax of a cast to an intersection type `(A & B)` a diagnostic
/// reports at, keyed in [`JavaSites::intersection_casts`] by the cast.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntersectionCastSite {
    /// Where the opening parenthesis stands, as javac's tree for the
    /// intersection does.
    pub open: TextSize,
    /// The components, in source order.
    pub components: Box<[JavacSite]>,
}

/// The syntax of a Java class instance creation `new T(...)` a diagnostic
/// reports at, keyed in [`JavaSites::creations`] by the creation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreationSite {
    /// The `new` keyword.
    pub new_keyword: Option<TextRange>,
    /// The end of the argument list.
    pub arguments_end: Option<TextSize>,
    /// The created class type.
    pub class_type: Option<JavacSite>,
    /// An anonymous class's body: its range and its first token's start.
    pub class_body: Option<(TextRange, TextSize)>,
    /// The `{` that opens an anonymous class's body.
    pub class_body_brace: Option<TextRange>,
}

/// One explicit type argument a Java call, creation or method reference
/// writes, `Integer` in `List.<Integer>of()`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExplicitTypeArgument {
    /// The argument's position in the type argument list.
    pub index: usize,
    /// The type as written.
    pub type_ref: vlie_def::TypeRef,
    /// Where javac reports the argument.
    pub site: JavacSite,
}

/// The syntax of a Java method reference a diagnostic reads, keyed in
/// [`JavaSites::method_refs`] by the reference.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct MethodRefSite {
    /// The qualifier before `::`, where javac reports a reference whose
    /// target type misuses a value-based class.
    pub qualifier: Option<JavacSite>,
    /// Whether the qualifier is written as a class type, which the CST
    /// check of type positions sees.
    pub class_type_qualifier: bool,
    /// Whether explicit type arguments stand on the qualifier,
    /// `List<String>::size`.
    pub qualifier_type_args: bool,
    /// Whether explicit type arguments stand after the `::`,
    /// `List::<String>of`.
    pub method_type_args: bool,
}

/// A Java variable whose declaration names no type, `var x` or a lambda's
/// bare `x`, keyed in [`JavaSites::implicit_variables`] by its binding.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ImplicitVariable {
    /// The declaration's first token past an enhanced `for`'s `for (`.
    pub first_token: TextRange,
    /// Where the lint settings that apply to the declaration are read: the
    /// start of the construct around it.
    pub scope_start: TextSize,
}

/// A Java `catch` clause, keyed in [`JavaSites::catch_clauses`] by its
/// block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatchSite {
    /// `catch (T e)`, where javac reports an error about the clause.
    pub header: Option<TextRange>,
    /// Each alternative of a multi-catch, in order; empty for a clause
    /// that catches one type.
    pub alternatives: Box<[TextRange]>,
}

/// One label of a Java switch case, in the order the case writes them.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CaseLabelSite<'db> {
    /// `default`.
    Default(TextRange),
    /// A type pattern, `String s`, and its range.
    TypePattern(PatId<'db>, TextRange),
    /// Any other label the body lowered to a pattern: a constant, an enum
    /// constant or `null`.
    Other(PatId<'db>),
}

/// One case or rule of a Java switch, keyed in [`JavaSites::switch_cases`]
/// by the switch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwitchCaseSite<'db> {
    /// The `case` keyword.
    pub case_keyword: Option<TextRange>,
    /// Whether the case has a guard, `when ...`.
    pub guarded: bool,
    /// The guard's expression, when the body lowered it.
    pub guard: Option<ExprId<'db>>,
    /// The labels before the case's `->`, `:` or `when`.
    pub labels: Box<[CaseLabelSite<'db>]>,
}

/// The body's own varargs parameter when its method or constructor is
/// annotated `@SafeVarargs`, with the modifiers JLS 9.6.4.7 weighs.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SafeVarargsParameter<'db> {
    /// The parameter.
    pub binding: BindingId<'db>,
    /// Whether the declaration is a constructor.
    pub constructor: bool,
    /// Whether the method is `static`.
    pub is_static: bool,
    /// Whether the method is `final`.
    pub is_final: bool,
    /// Whether the method is `private`.
    pub is_private: bool,
}

/// A local class's declaration as the Lombok `@Helper` rewrite reads it,
/// in [`JavaSites::local_classes`] at the class's index in
/// `Body::local_classes`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalClassSite {
    /// The class declaration's range.
    pub declared: TextRange,
    /// The innermost block, or switch block statement group, that holds the
    /// declaration: the end of its scope (JLS 6.3).
    pub block: Option<TextRange>,
    /// The names each annotation on the class writes, `["lombok",
    /// "experimental", "Helper"]`.
    pub annotations: Box<[Box<[SmolStr]>]>,
}

/// The Java syntax a diagnostic of the inference walk reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JavaSites<'db> {
    /// The selection of a member a call, a field access or a simple name
    /// names, from the `.` before the name, or before the name's explicit
    /// type arguments, through the name, where a `.` precedes it.
    pub member_selections: FxHashMap<ExprId<'db>, TextRange>,
    /// Each class instance creation `new T(...)`.
    pub creations: FxHashMap<ExprId<'db>, CreationSite>,
    /// Where javac's tree for each call or creation that takes an argument
    /// stands, the `(` of a call's arguments, at which javac reports a
    /// lambda argument that fails the invocation's inference.
    pub invocation_positions: FxHashMap<ExprId<'db>, TextSize>,
    /// Where javac reports about each argument of a call or a creation,
    /// with the parentheses around it, which the body drops.
    pub argument_sites: FxHashMap<ExprId<'db>, JavacSite>,
    /// Where javac's tree for the value of each `return` that has one
    /// stands, keyed by the `return`: the parentheses around the value,
    /// which the body drops, count, and a value the parser couldn't read
    /// stands at the token found in its place.
    pub return_value_positions: FxHashMap<ExprId<'db>, TextSize>,
    /// Where each `throw` statement stands, at which javac reports an
    /// operand that is no `Throwable`, keyed by the `throw`.
    pub throw_positions: FxHashMap<ExprId<'db>, TextSize>,
    /// The explicit type arguments of a call, a creation or a method
    /// reference, for one that writes some.
    pub explicit_type_arguments: FxHashMap<ExprId<'db>, Box<[ExplicitTypeArgument]>>,
    /// Each method reference.
    pub method_refs: FxHashMap<ExprId<'db>, MethodRefSite>,
    /// The start of the header of each local variable, its first modifier
    /// or its type, keyed by the variable's pattern.
    pub local_header_starts: FxHashMap<PatId<'db>, TextSize>,
    /// The local variables declared with a type and an initializer whose
    /// declaration declares them alone, without brackets after the name.
    pub sole_declarators: FxHashSet<PatId<'db>>,
    /// The variables a `var` declaration declares after its first. javac
    /// infers each from its initializer, whatever brackets are written with
    /// it, while brackets on the first make it an array.
    pub later_var_declarators: FxHashSet<PatId<'db>>,
    /// Each variable whose declaration names no type.
    pub implicit_variables: FxHashMap<BindingId<'db>, ImplicitVariable>,
    /// The variables javac gives a type tree made from their inferred type,
    /// each with that tree's position: a lambda parameter written bare, at
    /// its name, or as `var`, and an enhanced `for` variable written as
    /// `var`, at the `var` (`Attr.visitLambda`, `Attr.visitForeachLoop`). A
    /// local `var` with an initializer gets its tree only after its
    /// declaration is checked (`Attr.visitVarDef`), so it isn't one.
    pub inferred_type_variables: Box<[(BindingId<'db>, TextRange)]>,
    /// The type of each cast to an intersection type.
    pub intersection_casts: FxHashMap<ExprId<'db>, IntersectionCastSite>,
    /// Each cast whose type is annotated.
    pub annotated_casts: FxHashSet<ExprId<'db>>,
    /// The selection of the last name of each class literal, `.Old` in
    /// `p.Old.class`.
    pub class_literal_names: FxHashMap<ExprId<'db>, TextRange>,
    /// Each `catch` clause.
    pub catch_clauses: FxHashMap<ExprId<'db>, CatchSite>,
    /// The lambdas written as an argument of an invocation, through any
    /// parentheses.
    pub argument_lambdas: FxHashSet<ExprId<'db>>,
    /// The lambdas whose body is written as a conditional or a `switch`
    /// expression, which can't be `void` (JLS 15.25, 15.28.1).
    pub conditional_lambda_bodies: FxHashSet<ExprId<'db>>,
    /// The lambdas whose body is written in parentheses, which makes no
    /// statement expression (JLS 14.8).
    pub parenthesized_lambda_bodies: FxHashSet<ExprId<'db>>,
    /// The cases of each switch, in order.
    pub switch_cases: FxHashMap<ExprId<'db>, Box<[SwitchCaseSite<'db>]>>,
    /// The body's own `@SafeVarargs` varargs parameter.
    pub safe_varargs: Option<SafeVarargsParameter<'db>>,
    /// The names of the field access chain a simple name is the receiver
    /// of, the name itself first, each with its range, `a`, `b` and `c` for
    /// `a` in `a.b.c`.
    pub dotted_names: FxHashMap<ExprId<'db>, Box<[(SmolStr, TextRange)]>>,
    /// The field accesses that, with every receiver under them, are names,
    /// such as each access of `java.util.UUID`. An access through a call, a
    /// `this` or any other expression isn't one. [`Self::qualified_name`]
    /// spells one from the body, so a chain's names are stored once, in the
    /// body.
    pub name_chains: FxHashSet<ExprId<'db>>,
    /// Each local class the body declares, in `Body::local_classes` order,
    /// `None` for one whose declaration isn't found.
    pub local_classes: Box<[Option<LocalClassSite>]>,
}

/// The Kotlin syntax the inference walk reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KotlinSites<'db> {
    /// The names and selections written as the receiver of a `.`, the
    /// callee of a call or the left side of a callable reference, the
    /// places a class name stands as a qualifier.
    pub qualifier_names: FxHashSet<ExprId<'db>>,
    /// Each name `it` and call of `it`, with the innermost lambda around it
    /// that is written without a parameter list, whose implicit
    /// parameter it can name. An `it` with no such lambda around it isn't
    /// listed.
    pub implicit_it: FxHashMap<ExprId<'db>, ParameterlessLambda<'db>>,
    /// The lambda literals written without a parameter list, `{ it }` and
    /// `{ true }` but not `{ -> true }` or an anonymous `fun`, which Kotlin
    /// gives the implicit parameter `it` when their target takes one. Each
    /// comes with the next such lambda around it, whose parameter an `it`
    /// inside names when this one takes none.
    ///
    /// [`Self::parameterless_lambda_around`] reads the link.
    pub(crate) implicit_parameter_lambdas: FxHashMap<ExprId<'db>, Option<ParameterlessLambda<'db>>>,
    /// The innermost such lambda around each class the body declares, whose
    /// parameter an `it` in a member of the class can name. A class with no
    /// such lambda around it isn't listed.
    pub class_lambdas: FxHashMap<vlie_salsa::InnerClass, ParameterlessLambda<'db>>,
    /// The simple names that name a `context(...)` parameter of a function
    /// or property around them, which the body resolver doesn't surface.
    pub context_parameter_names: FxHashSet<ExprId<'db>>,
    /// The names of the dotted chain a simple name heads, the name itself
    /// first, each with its range, `a.b.c` for `a`.
    pub dotted_names: FxHashMap<ExprId<'db>, Box<[(SmolStr, TextRange)]>>,
    /// The lexical block that holds each source local declaration.
    pub local_declaration_blocks: FxHashMap<BindingId<'db>, TextRange>,
    /// Where each local class the body declares stands and is in scope, in
    /// `Body::local_classes` order; `None` for one whose syntax is gone.
    pub local_classes: Box<[Option<LocalClassScope>]>,
}

impl<'db> KotlinSites<'db> {
    /// Whether `lambda` is a lambda literal written without a parameter list.
    pub fn is_parameterless_lambda(&self, lambda: ExprId<'db>) -> bool {
        self.implicit_parameter_lambdas.contains_key(&lambda)
    }

    /// The next lambda without a parameter list around the lambda `lambda`,
    /// which is one itself. Each call is a step of a walk outward, counted
    /// as `scope_steps`: a walk from each `it` of nested lambdas costs the
    /// square of their depth.
    pub fn parameterless_lambda_around(
        &self,
        lambda: ExprId<'db>,
    ) -> Option<ParameterlessLambda<'db>> {
        crate::counters::SCOPE_STEPS.incr();
        self.implicit_parameter_lambdas
            .get(&lambda)
            .copied()
            .flatten()
    }
}

/// The name of a Kotlin lambda's implicit parameter.
pub const IMPLICIT_PARAMETER: &str = "it";

/// A Kotlin lambda literal written without a parameter list, as an
/// expression inside it sees it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ParameterlessLambda<'db> {
    /// A lambda of the expression's own body.
    Own(ExprId<'db>),
    /// A lambda of a body around the class whose member the expression's
    /// body is, which numbers its expressions differently.
    Enclosing,
}

/// Where the name of a local class is in scope: from its declaration to the
/// end of the block that holds it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct LocalClassScope {
    /// The class declaration's range.
    pub declared: TextRange,
    /// The range of the block, or in Java also the switch block statement
    /// group, that holds the declaration.
    pub block: TextRange,
}

/// The resource an implicit try-with-resources `close()` closes.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ResourceClose<'db> {
    /// A resource that declares its variable, `try (R r = ...)`.
    Declared(BindingId<'db>),
    /// A resource that names an existing variable, `try (r)`: the
    /// expression as written, whose value a synthetic variable holds.
    Expression(ExprId<'db>),
}

impl<'db> JavaSites<'db> {
    /// The names the field access `expr` of `body` spells when it is one of
    /// [`Self::name_chains`], in order, `java`, `util` and `UUID` for
    /// `java.util.UUID`; `None` for any other expression.
    pub fn qualified_name(
        &self,
        body: &crate::Body<'db>,
        expr: ExprId<'db>,
    ) -> Option<Vec<SmolStr>> {
        if !self.name_chains.contains(&expr) {
            return None;
        }
        let mut names = Vec::new();
        let mut cur = expr;
        loop {
            match &body.exprs[cur] {
                crate::Expr::FieldAccess { receiver, name } => {
                    names.push(name.clone());
                    cur = *receiver;
                }
                crate::Expr::Path(path) => {
                    names.extend(path.segments.iter().rev().cloned());
                    break;
                }
                _ => return None,
            }
        }
        names.reverse();
        Some(names)
    }
}

impl<'db> BodySourceMap<'db> {
    /// The range of the identifier that names `binding` where it's declared,
    /// or `None` for a synthetic binding, which no identifier names.
    pub fn binding_name_range(&self, binding: BindingId<'db>) -> Option<TextRange> {
        self.binding_names.get(binding).copied()
    }

    /// Whether `binding` is the name of a Kotlin local function.
    pub fn is_kotlin_local_function(&self, binding: BindingId<'db>) -> bool {
        self.binding_map_back
            .get(binding)
            .and_then(|ptr| ptr.as_ref())
            .is_some_and(|ptr| ptr.kind == vlie_common::SyntaxKind::KT_FUN_DECL)
    }

    /// The range `expr` was lowered from, or an empty range for a synthetic
    /// expression, which has no syntax of its own. Callers read that
    /// emptiness as the sign of a synthetic expression, so a diagnostic about
    /// one reads [`Self::expr_diagnostic_range`] instead.
    pub fn expr_range(&self, expr: ExprId<'db>) -> TextRange {
        self.expr_map_back
            .get(expr)
            .and_then(|ptr| ptr.as_ref())
            .map(|ptr| ptr.range)
            .unwrap_or_default()
    }

    /// The range of the node `pat` was lowered from, or an empty range for a
    /// synthetic pattern.
    pub fn pat_range(&self, pat: PatId<'db>) -> TextRange {
        self.pat_map_back
            .get(pat)
            .and_then(|ptr| ptr.as_ref())
            .map(|ptr| ptr.range)
            .unwrap_or_default()
    }

    /// The range of the node that declares `binding`, or an empty range for
    /// a synthetic binding.
    pub fn binding_range(&self, binding: BindingId<'db>) -> TextRange {
        self.binding_map_back
            .get(binding)
            .and_then(|ptr| ptr.as_ref())
            .map(|ptr| ptr.range)
            .unwrap_or_default()
    }

    /// The range a diagnostic about `expr` is reported at.
    ///
    /// A desugared `for` loop's operations on what it iterates over, a
    /// destructuring `componentN()` call or field access and a
    /// try-with-resources `close()` call have no syntax of their own, and
    /// every diagnostic must point at source text, so this walks toward the
    /// nearest expression that has some: a recorded report site, a call's or
    /// a field access's receiver, what a `for` operation applies to, or the declaration a local reference names.
    pub fn expr_diagnostic_range(
        &self,
        body: &crate::Body<'db>,
        mut expr: ExprId<'db>,
    ) -> TextRange {
        loop {
            let range = self.expr_range(expr);
            if !range.is_empty() {
                return range;
            }
            if let Some(site) = self.report_sites.get(&expr) {
                return site.range;
            }
            match &body.exprs[expr] {
                crate::Expr::Call {
                    receiver: Some(r), ..
                } => expr = *r,
                crate::Expr::FieldAccess { receiver, .. } => expr = *receiver,
                crate::Expr::ForEach { source, .. } => expr = *source,
                crate::Expr::LocalRef(binding) => return self.binding_range(*binding),
                _ => return range,
            }
        }
    }
}
