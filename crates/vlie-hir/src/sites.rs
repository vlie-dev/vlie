// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Owned Java and Kotlin syntax sites indexed by body-local HIR identities.

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use text_size::{TextRange, TextSize};

use crate::source_map::{to_file_offset, to_file_range};
use crate::{BindingId, ExprId, PatId};

/// The syntax of one body the inference walk reads, recorded from the tree
/// apart from the body so that a reader of the body alone pays nothing for
/// it (ADR-0862). The `body_sites` query computes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BodySites<'db> {
    /// The sites the inference walk reports a Java diagnostic at.
    pub(crate) java: JavaSites<'db>,
    /// The sites the inference walk reads from Kotlin syntax.
    pub(crate) kotlin: KotlinSites<'db>,
}

impl<'db> BodySites<'db> {
    pub(crate) fn make_relative(&mut self, base: TextSize) {
        if base == TextSize::default() {
            return;
        }
        let java = &mut self.java;
        for map in [&mut java.member_selections, &mut java.class_literal_names] {
            for range in map.values_mut() {
                *range -= base;
            }
        }
        for at in java.invocation_positions.values_mut() {
            *at -= base;
        }
        for at in java.local_header_starts.values_mut() {
            *at -= base;
        }
        for site in java.creations.values_mut() {
            if let Some(range) = &mut site.new_keyword {
                *range -= base;
            }
            if let Some(at) = &mut site.arguments_end {
                *at -= base;
            }
            if let Some(site) = &mut site.class_type {
                site.make_relative(base);
            }
            if let Some((range, at)) = &mut site.class_body {
                *range -= base;
                *at -= base;
            }
            if let Some(range) = &mut site.class_body_brace {
                *range -= base;
            }
        }
        for site in java.argument_sites.values_mut() {
            site.make_relative(base);
        }
        for at in java.return_value_positions.values_mut() {
            *at -= base;
        }
        for at in java.throw_positions.values_mut() {
            *at -= base;
        }
        for site in java.intersection_casts.values_mut() {
            site.open -= base;
            for component in &mut site.components {
                component.make_relative(base);
            }
        }
        for args in java.explicit_type_arguments.values_mut() {
            for arg in args {
                arg.site.make_relative(base);
            }
        }
        for site in java.method_refs.values_mut() {
            if let Some(site) = &mut site.qualifier {
                site.make_relative(base);
            }
        }
        for site in java.implicit_variables.values_mut() {
            site.first_token -= base;
            site.scope_start -= base;
        }
        for (_, range) in &mut java.inferred_type_variables {
            *range -= base;
        }
        for site in java.catch_clauses.values_mut() {
            if let Some(range) = &mut site.header {
                *range -= base;
            }
            for range in &mut site.alternatives {
                *range -= base;
            }
        }
        for cases in java.switch_cases.values_mut() {
            for case in cases {
                if let Some(range) = &mut case.case_keyword {
                    *range -= base;
                }
                for label in &mut case.labels {
                    match label {
                        CaseLabelSite::Default(range) | CaseLabelSite::TypePattern(_, range) => {
                            range.0 -= base;
                        }
                        CaseLabelSite::Other(_) => {}
                    }
                }
            }
        }
        for chain in java
            .dotted_names
            .values_mut()
            .chain(self.kotlin.dotted_names.values_mut())
        {
            for (_, range) in chain {
                *range -= base;
            }
        }
        for site in java.local_classes.iter_mut().flatten() {
            site.declared -= base;
            if let Some(range) = &mut site.block {
                *range -= base;
            }
        }
        for range in self.kotlin.local_declaration_blocks.values_mut() {
            *range -= base;
        }
        for range in self
            .kotlin
            .anonymous_supertype_arguments
            .iter_mut()
            .flatten()
        {
            *range -= base;
        }
        for site in self.kotlin.local_classes.iter_mut().flatten() {
            site.declared -= base;
            site.block -= base;
        }
    }

    /// Java diagnostic sites for this body.
    pub fn java(&self) -> &JavaSites<'db> {
        &self.java
    }

    /// Kotlin syntax sites for this body.
    pub fn kotlin(&self) -> &KotlinSites<'db> {
        &self.kotlin
    }

    /// The file ranges of the declaration and enclosing block of the
    /// local class at `index` in `Body::local_classes`.
    pub fn local_class_scope_at(
        &self,
        index: usize,
        body_base: TextSize,
    ) -> Option<(TextRange, TextRange)> {
        let scope = self.local_class_scope_in_body(index)?;
        Some((
            to_file_range(scope.declared, body_base),
            to_file_range(scope.block, body_base),
        ))
    }

    /// The local class scope relative to the owning body.
    pub fn local_class_scope_in_body(&self, index: usize) -> Option<LocalClassScope> {
        let scope = if let Some(scope) = self.kotlin.local_classes.get(index) {
            (*scope)?
        } else {
            let site = self.java.local_classes.get(index)?.as_ref()?;
            LocalClassScope {
                declared: site.declared,
                block: site.block?,
            }
        };
        Some(scope)
    }
}

/// Where javac reports a diagnostic about a construct: the construct's range
/// without its surrounding trivia, and the offset javac's tree puts it at.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct JavacSite {
    /// The construct's range, its leading and trailing trivia left out.
    pub(crate) range: TextRange,
    /// Where javac's tree for the construct stands.
    pub(crate) at: TextSize,
}

impl JavacSite {
    /// The construct's range in its own body.
    pub fn range_in_body(self) -> TextRange {
        self.range
    }

    /// The javac position in its own body.
    pub fn offset_in_body(self) -> TextSize {
        self.at
    }

    /// The construct's range in the current file.
    pub fn file_range(self, base: TextSize) -> TextRange {
        self.range + base
    }

    /// The javac position in the current file.
    pub fn file_offset(self, base: TextSize) -> TextSize {
        self.at + base
    }

    fn make_relative(&mut self, base: TextSize) {
        self.range -= base;
        self.at -= base;
    }
}

/// The syntax of a cast to an intersection type `(A & B)` a diagnostic
/// reports at, keyed by the cast.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntersectionCastSite {
    /// Where the opening parenthesis stands, as javac's tree for the
    /// intersection does.
    pub(crate) open: TextSize,
    /// The components, in source order.
    pub(crate) components: Box<[JavacSite]>,
}

impl IntersectionCastSite {
    /// The opening parenthesis in its owning body.
    pub fn offset_in_body(&self) -> TextSize {
        self.open
    }

    /// The components of the written type in source order.
    pub fn components(&self) -> &[JavacSite] {
        &self.components
    }
}

/// The syntax of a Java class instance creation `new T(...)` a diagnostic
/// reports at, keyed in `JavaSites::creations` by the creation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreationSite {
    /// The `new` keyword.
    pub(crate) new_keyword: Option<TextRange>,
    /// The end of the argument list.
    pub(crate) arguments_end: Option<TextSize>,
    /// The created class type.
    pub class_type: Option<JavacSite>,
    /// An anonymous class's body: its range and its first token's start.
    pub(crate) class_body: Option<(TextRange, TextSize)>,
    /// The `{` that opens an anonymous class's body.
    pub(crate) class_body_brace: Option<TextRange>,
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
/// `JavaSites::method_refs` by the reference.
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
/// bare `x`, keyed in `JavaSites::implicit_variables` by its binding.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ImplicitVariable {
    /// The declaration's first token past an enhanced `for`'s `for (`.
    pub(crate) first_token: TextRange,
    /// Where the lint settings that apply to the declaration are read: the
    /// start of the construct around it.
    pub(crate) scope_start: TextSize,
}

/// A Java `catch` clause, keyed in `JavaSites::catch_clauses` by its
/// block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatchSite {
    /// `catch (T e)`, where javac reports an error about the clause.
    pub(crate) header: Option<TextRange>,
    /// Each alternative of a multi-catch, in order; empty for a clause
    /// that catches one type.
    pub(crate) alternatives: Box<[TextRange]>,
}

/// Location of a Java switch label in its owning body.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct CaseLabelRange(pub(crate) TextRange);

impl CaseLabelRange {
    /// The range relative to the owning declaration.
    pub fn range_in_body(self) -> TextRange {
        self.0
    }

    /// The range in the current file.
    pub fn file_range(self, body_base: TextSize) -> TextRange {
        self.0 + body_base
    }
}

/// One label of a Java switch case, in the order the case writes them.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CaseLabelSite<'db> {
    /// `default`.
    Default(CaseLabelRange),
    /// A type pattern, `String s`, and its range.
    TypePattern(PatId<'db>, CaseLabelRange),
    /// Any other label the body lowered to a pattern: a constant, an enum
    /// constant or `null`.
    Other(PatId<'db>),
}

/// One case or rule of a Java switch, keyed in `JavaSites::switch_cases`
/// by the switch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwitchCaseSite<'db> {
    /// The `case` keyword.
    pub(crate) case_keyword: Option<TextRange>,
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
/// in `JavaSites::local_classes` at the class's index in
/// `Body::local_classes`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalClassSite {
    /// The class declaration's range.
    pub(crate) declared: TextRange,
    /// The innermost block, or switch block statement group, that holds the
    /// declaration: the end of its scope (JLS 6.3).
    pub(crate) block: Option<TextRange>,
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
    pub(crate) member_selections: FxHashMap<ExprId<'db>, TextRange>,
    /// Each class instance creation `new T(...)`.
    pub(crate) creations: FxHashMap<ExprId<'db>, CreationSite>,
    /// Where javac's tree for each call or creation that takes an argument
    /// stands, the `(` of a call's arguments, at which javac reports a
    /// lambda argument that fails the invocation's inference.
    pub(crate) invocation_positions: FxHashMap<ExprId<'db>, TextSize>,
    /// Where javac reports about each argument of a call or a creation,
    /// with the parentheses around it, which the body drops.
    pub(crate) argument_sites: FxHashMap<ExprId<'db>, JavacSite>,
    /// Where javac's tree for the value of each `return` that has one
    /// stands, keyed by the `return`: the parentheses around the value,
    /// which the body drops, count, and a value the parser couldn't read
    /// stands at the token found in its place.
    pub(crate) return_value_positions: FxHashMap<ExprId<'db>, TextSize>,
    /// Where each `throw` statement stands, at which javac reports an
    /// operand that is no `Throwable`, keyed by the `throw`.
    pub(crate) throw_positions: FxHashMap<ExprId<'db>, TextSize>,
    /// The explicit type arguments of a call, a creation or a method
    /// reference, for one that writes some.
    pub(crate) explicit_type_arguments: FxHashMap<ExprId<'db>, Box<[ExplicitTypeArgument]>>,
    /// Each method reference.
    pub(crate) method_refs: FxHashMap<ExprId<'db>, MethodRefSite>,
    /// The start of the header of each local variable, its first modifier
    /// or its type, keyed by the variable's pattern.
    pub(crate) local_header_starts: FxHashMap<PatId<'db>, TextSize>,
    /// The local variables declared with a type and an initializer whose
    /// declaration declares them alone, without brackets after the name.
    pub(crate) sole_declarators: FxHashSet<PatId<'db>>,
    /// The variables a `var` declaration declares after its first. javac
    /// infers each from its initializer, whatever brackets are written with
    /// it, while brackets on the first make it an array.
    pub(crate) later_var_declarators: FxHashSet<PatId<'db>>,
    /// Each variable whose declaration names no type.
    pub(crate) implicit_variables: FxHashMap<BindingId<'db>, ImplicitVariable>,
    /// The variables javac gives a type tree made from their inferred type,
    /// each with that tree's position: a lambda parameter written bare, at
    /// its name, or as `var`, and an enhanced `for` variable written as
    /// `var`, at the `var` (`Attr.visitLambda`, `Attr.visitForeachLoop`). A
    /// local `var` with an initializer gets its tree only after its
    /// declaration is checked (`Attr.visitVarDef`), so it isn't one.
    pub(crate) inferred_type_variables: Box<[(BindingId<'db>, TextRange)]>,
    /// The type of each cast to an intersection type.
    pub(crate) intersection_casts: FxHashMap<ExprId<'db>, IntersectionCastSite>,
    /// Each cast whose type is annotated.
    pub(crate) annotated_casts: FxHashSet<ExprId<'db>>,
    /// The selection of the last name of each class literal, `.Old` in
    /// `p.Old.class`.
    pub(crate) class_literal_names: FxHashMap<ExprId<'db>, TextRange>,
    /// Each `catch` clause.
    pub(crate) catch_clauses: FxHashMap<ExprId<'db>, CatchSite>,
    /// The lambdas written as an argument of an invocation, through any
    /// parentheses.
    pub(crate) argument_lambdas: FxHashSet<ExprId<'db>>,
    /// The lambdas whose body is written as a conditional or a `switch`
    /// expression, which can't be `void` (JLS 15.25, 15.28.1).
    pub(crate) conditional_lambda_bodies: FxHashSet<ExprId<'db>>,
    /// The lambdas whose body is written in parentheses, which makes no
    /// statement expression (JLS 14.8).
    pub(crate) parenthesized_lambda_bodies: FxHashSet<ExprId<'db>>,
    /// The cases of each switch, in order.
    pub(crate) switch_cases: FxHashMap<ExprId<'db>, Box<[SwitchCaseSite<'db>]>>,
    /// The body's own `@SafeVarargs` varargs parameter.
    pub(crate) safe_varargs: Option<SafeVarargsParameter<'db>>,
    /// The names of the field access chain a simple name is the receiver
    /// of, the name itself first, each with its range, `a`, `b` and `c` for
    /// `a` in `a.b.c`.
    pub(crate) dotted_names: FxHashMap<ExprId<'db>, Box<[(SmolStr, TextRange)]>>,
    /// The field accesses that, with every receiver under them, are names,
    /// such as each access of `java.util.UUID`. An access through a call, a
    /// `this` or any other expression isn't one. [`Self::qualified_name`]
    /// spells one from the body, so a chain's names are stored once, in the
    /// body.
    pub(crate) name_chains: FxHashSet<ExprId<'db>>,
    /// Each local class the body declares, in `Body::local_classes` order,
    /// `None` for one whose declaration isn't found.
    pub(crate) local_classes: Box<[Option<LocalClassSite>]>,
}

/// The Kotlin syntax the inference walk reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KotlinSites<'db> {
    /// The names and selections written as the receiver of a `.`, the
    /// callee of a call or the left side of a callable reference, the
    /// places a class name stands as a qualifier.
    pub(crate) qualifier_names: FxHashSet<ExprId<'db>>,
    /// Each name `it`, and each bare call `it(..)`, with the innermost lambda
    /// around it that is written without a parameter list, whose implicit
    /// parameter it can name. An `it` with no such lambda around it isn't
    /// listed.
    pub(crate) implicit_it: FxHashMap<ExprId<'db>, ParameterlessLambda<'db>>,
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
    pub(crate) class_lambdas: FxHashMap<vlie_salsa::InnerClass, ParameterlessLambda<'db>>,
    /// The names of the dotted chain a simple name heads, the name itself
    /// first, each with its range, `a.b.c` for `a`.
    pub(crate) dotted_names: FxHashMap<ExprId<'db>, Box<[(SmolStr, TextRange)]>>,
    /// The lexical block that holds each source local declaration.
    pub(crate) local_declaration_blocks: FxHashMap<BindingId<'db>, TextRange>,
    /// Where each local class the body declares stands and is in scope, in
    /// `Body::local_classes` order; `None` for one whose syntax is gone.
    pub(crate) local_classes: Box<[Option<LocalClassScope>]>,
    pub(crate) anonymous_supertype_arguments: Box<[Option<TextRange>]>,
}

impl<'db> KotlinSites<'db> {
    /// The names and positions of a dotted chain.
    pub fn dotted_names_in_body(&self, id: &ExprId<'db>) -> Option<&[(SmolStr, TextRange)]> {
        self.dotted_names.get(id).map(Box::as_ref)
    }

    /// The parameterless lambda whose implicit parameter is named.
    pub fn implicit_it(&self, id: &ExprId<'db>) -> Option<&ParameterlessLambda<'db>> {
        self.implicit_it.get(id)
    }

    /// The lambda enclosing a body-local class.
    pub fn class_lambda(&self, id: &vlie_salsa::InnerClass) -> Option<&ParameterlessLambda<'db>> {
        self.class_lambdas.get(id)
    }

    /// The lexical block that declares the local, in the current file.
    pub fn local_declaration_block_at(
        &self,
        id: BindingId<'db>,
        body_base: TextSize,
    ) -> Option<TextRange> {
        self.local_declaration_block_in_body(id)
            .map(|range| to_file_range(range, body_base))
    }

    /// The lexical block that declares the local, relative to this body.
    pub fn local_declaration_block_in_body(&self, id: BindingId<'db>) -> Option<TextRange> {
        self.local_declaration_blocks.get(&id).copied()
    }

    /// Whether the simple name is in a qualifier position.
    pub fn is_qualifier_name(&self, id: &ExprId<'db>) -> bool {
        self.qualifier_names.contains(id)
    }

    /// The superclass argument lists of Kotlin object literals, in body order.
    pub fn anonymous_supertype_arguments_in_body(&self) -> &[Option<TextRange>] {
        &self.anonymous_supertype_arguments
    }

    /// Local class scopes in the body's local class index order.
    pub fn local_class_scopes(&self) -> &[Option<LocalClassScope>] {
        &self.local_classes
    }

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
    pub(crate) declared: TextRange,
    /// The range of the block, or in Java also the switch block statement
    /// group, that holds the declaration.
    pub(crate) block: TextRange,
}

impl<'db> JavaSites<'db> {
    /// The selected member range relative to the owning body.
    pub fn member_selection_in_body(&self, id: &ExprId<'db>) -> Option<&TextRange> {
        self.member_selections.get(id)
    }

    /// The selected member range in the current file.
    pub fn member_selection_at(&self, id: &ExprId<'db>, body_base: TextSize) -> Option<TextRange> {
        self.member_selection_in_body(id)
            .map(|range| to_file_range(*range, body_base))
    }

    /// The sites of a class instance creation.
    pub fn creation(&self, id: &ExprId<'db>) -> Option<&CreationSite> {
        self.creations.get(id)
    }

    /// The reported offset of an invocation.
    pub fn invocation_position_in_body(&self, id: &ExprId<'db>) -> Option<&TextSize> {
        self.invocation_positions.get(id)
    }

    /// The reported offset of an invocation in the current file.
    pub fn invocation_position_at(
        &self,
        id: &ExprId<'db>,
        body_base: TextSize,
    ) -> Option<TextSize> {
        self.invocation_position_in_body(id)
            .map(|at| to_file_offset(*at, body_base))
    }

    /// The diagnostic site of an argument.
    pub fn argument_site(&self, id: &ExprId<'db>) -> Option<&JavacSite> {
        self.argument_sites.get(id)
    }

    /// The javac position of the value of a return.
    pub fn return_value_position_in_body(&self, id: &ExprId<'db>) -> Option<&TextSize> {
        self.return_value_positions.get(id)
    }

    /// The javac position of a throw statement.
    pub fn throw_position_in_body(&self, id: &ExprId<'db>) -> Option<&TextSize> {
        self.throw_positions.get(id)
    }

    /// The explicitly written type arguments.
    pub fn explicit_type_arguments(&self, id: &ExprId<'db>) -> Option<&[ExplicitTypeArgument]> {
        self.explicit_type_arguments.get(id).map(Box::as_ref)
    }

    /// The syntax of a method reference.
    pub fn method_ref(&self, id: &ExprId<'db>) -> Option<&MethodRefSite> {
        self.method_refs.get(id)
    }

    /// The start of the local declaration header.
    pub fn local_header_start_in_body(&self, id: &PatId<'db>) -> Option<&TextSize> {
        self.local_header_starts.get(id)
    }

    /// The site of an implicitly typed variable.
    pub fn implicit_variable(&self, id: &BindingId<'db>) -> Option<&ImplicitVariable> {
        self.implicit_variables.get(id)
    }

    /// The selected name of a class literal.
    pub fn class_literal_name_in_body(&self, id: &ExprId<'db>) -> Option<&TextRange> {
        self.class_literal_names.get(id)
    }

    /// The site of a catch clause.
    pub fn catch_clause(&self, id: &ExprId<'db>) -> Option<&CatchSite> {
        self.catch_clauses.get(id)
    }

    /// The cases of a switch.
    pub fn switch_cases(&self, id: &ExprId<'db>) -> Option<&[SwitchCaseSite<'db>]> {
        self.switch_cases.get(id).map(Box::as_ref)
    }

    /// The names and positions of a dotted chain.
    pub fn dotted_names_in_body(&self, id: &ExprId<'db>) -> Option<&[(SmolStr, TextRange)]> {
        self.dotted_names.get(id).map(Box::as_ref)
    }

    /// Whether the variable is declared alone.
    pub fn is_sole_declarator(&self, id: &PatId<'db>) -> bool {
        self.sole_declarators.contains(id)
    }

    /// Whether a variable follows the first declarator in a `var` declaration.
    pub fn is_later_var_declarator(&self, id: &PatId<'db>) -> bool {
        self.later_var_declarators.contains(id)
    }

    /// The syntax of a cast to an intersection type.
    pub fn intersection_cast(&self, id: &ExprId<'db>) -> Option<&IntersectionCastSite> {
        self.intersection_casts.get(id)
    }

    /// Whether the cast writes a type annotation.
    pub fn is_annotated_cast(&self, id: &ExprId<'db>) -> bool {
        self.annotated_casts.contains(id)
    }

    /// Whether the lambda is an argument of an invocation.
    pub fn is_argument_lambda(&self, id: &ExprId<'db>) -> bool {
        self.argument_lambdas.contains(id)
    }

    /// Whether any lambda in the body is written as an invocation argument.
    pub fn has_argument_lambdas(&self) -> bool {
        !self.argument_lambdas.is_empty()
    }

    /// Whether a lambda body is a conditional or switch expression.
    pub fn has_conditional_lambda_body(&self, id: &ExprId<'db>) -> bool {
        self.conditional_lambda_bodies.contains(id)
    }

    /// Whether a lambda body is written in parentheses.
    pub fn has_parenthesized_lambda_body(&self, id: &ExprId<'db>) -> bool {
        self.parenthesized_lambda_bodies.contains(id)
    }

    /// The variables whose inferred type tree has a source position.
    pub fn inferred_type_variables_in_body(&self) -> &[(BindingId<'db>, TextRange)] {
        &self.inferred_type_variables
    }

    /// The body's own varargs parameter annotated with SafeVarargs.
    pub fn safe_varargs(&self) -> Option<SafeVarargsParameter<'db>> {
        self.safe_varargs
    }

    /// The local class site indexed by the body's local class index.
    pub fn local_class(&self, index: usize) -> Option<&LocalClassSite> {
        self.local_classes.get(index)?.as_ref()
    }

    /// Whether the expression is a chain of simple names.
    pub fn is_name_chain(&self, expr: &ExprId<'db>) -> bool {
        self.name_chains.contains(expr)
    }

    /// Record a field access whose receiver chain consists entirely of names.
    pub fn record_name_chain(&mut self, expr: ExprId<'db>) {
        self.name_chains.insert(expr);
    }

    /// The names the field access `expr` of `body` spells when it is one of
    /// a recorded name chain, in order, `java`, `util` and `UUID` for
    /// `java.util.UUID`; `None` for any other expression.
    pub fn qualified_name(
        &self,
        body: &crate::Body<'db>,
        expr: ExprId<'db>,
    ) -> Option<Vec<SmolStr>> {
        if !self.is_name_chain(&expr) {
            return None;
        }
        let mut names = Vec::new();
        let mut cur = expr;
        for _ in 0..=body.exprs.len() {
            if (cur.into_raw().into_u32() as usize) >= body.exprs.len() {
                return None;
            }
            match &body.exprs[cur] {
                crate::Expr::FieldAccess { receiver, name } => {
                    names.push(name.clone());
                    cur = *receiver;
                }
                crate::Expr::Path(path) => {
                    names.extend(path.segments.iter().rev().cloned());
                    names.reverse();
                    return Some(names);
                }
                _ => return None,
            }
        }
        None
    }
}

impl CreationSite {
    /// The new keyword relative to this body.
    pub fn new_keyword_in_body(&self) -> Option<TextRange> {
        self.new_keyword
    }
    /// The arguments end relative to this body.
    pub fn arguments_end_in_body(&self) -> Option<TextSize> {
        self.arguments_end
    }
    /// The class body relative to this body.
    pub fn class_body_in_body(&self) -> Option<(TextRange, TextSize)> {
        self.class_body
    }
    /// The class body brace relative to this body.
    pub fn class_body_brace_in_body(&self) -> Option<TextRange> {
        self.class_body_brace
    }
}

impl ImplicitVariable {
    /// The first token relative to this body.
    pub fn first_token_in_body(&self) -> TextRange {
        self.first_token
    }
    /// The scope start relative to this body.
    pub fn scope_start_in_body(&self) -> TextSize {
        self.scope_start
    }
}

impl CatchSite {
    /// The header relative to this body.
    pub fn header_in_body(&self) -> Option<TextRange> {
        self.header
    }
    /// The alternatives relative to this body.
    pub fn alternatives_in_body(&self) -> &[TextRange] {
        &self.alternatives
    }
}

impl SwitchCaseSite<'_> {
    /// The case keyword relative to this body.
    pub fn case_keyword_in_body(&self) -> Option<TextRange> {
        self.case_keyword
    }
}

impl LocalClassSite {
    /// The declared relative to this body.
    pub fn declared_in_body(&self) -> TextRange {
        self.declared
    }
    /// The block relative to this body.
    pub fn block_in_body(&self) -> Option<TextRange> {
        self.block
    }
}

impl LocalClassScope {
    /// The declared relative to this body.
    pub fn declared_in_body(&self) -> TextRange {
        self.declared
    }
    /// The block relative to this body.
    pub fn block_in_body(&self) -> TextRange {
        self.block
    }
}
