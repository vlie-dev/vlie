// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What evaluating an expression can do and what it depends on, read from
//! its syntax and the declarations it names.
//!
//! A form that isn't known to be plain counts as running code, so a missing
//! case refuses a rewrite rather than changing what a program does.

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashSet;
use vlie_common::Language;
use vlie_common::SyntaxKind::{self, *};
use vlie_def::{Item, MemberItem, Modifiers};
use vlie_hir::{DefKind, MemberId};
use vlie_parser::{SyntaxNode, SyntaxToken, positioning::significant_range};
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId, VlieDatabase};
use vlie_types::{Type, TypeKind};

use crate::refactor::selection::primitive;
use crate::references::ReferenceKind;

/// A set of effects.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::refactor) struct Effects(u8);

impl Effects {
    pub(in crate::refactor) const NONE: Self = Self(0);
    /// Reads what running code can write.
    const SHARED_READ: Self = Self(1);
    /// Reads a local variable that only its own body writes.
    const LOCAL_READ: Self = Self(1 << 1);
    /// Can throw instead of having a value.
    pub(in crate::refactor) const THROW: Self = Self(1 << 2);
    /// Writes a local variable.
    const LOCAL_WRITE: Self = Self(1 << 3);
    /// Runs code that can do anything.
    pub(in crate::refactor) const RUN: Self = Self(1 << 4);

    const fn and(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    fn any(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    /// Whether leaving the evaluation out changes what the program does.
    pub(in crate::refactor) fn matter(self) -> bool {
        self.any(Self::THROW.and(Self::LOCAL_WRITE).and(Self::RUN))
    }

    /// Whether each evaluation gives the same value until the code that owns
    /// the variables it reads writes one, and does nothing else.
    pub(in crate::refactor) fn is_steady(self) -> bool {
        !self.any(Self::SHARED_READ) && !self.matter()
    }

    /// Whether the order of two evaluations can be told apart.
    pub(in crate::refactor) fn order_matters(self, other: Self) -> bool {
        let disturbs = |a: Self, b: Self| {
            a.any(Self::RUN) && b.any(Self::RUN.and(Self::THROW).and(Self::SHARED_READ))
                || a.any(Self::LOCAL_WRITE)
                    && b.any(
                        Self::LOCAL_READ
                            .and(Self::LOCAL_WRITE)
                            .and(Self::THROW)
                            .and(Self::RUN),
                    )
        };
        disturbs(self, other) || disturbs(other, self)
    }
}

impl std::ops::BitOrAssign for Effects {
    fn bitor_assign(&mut self, other: Self) {
        *self = self.and(other);
    }
}

/// Reads the effects of the expressions of one file.
pub(in crate::refactor) struct Evaluation<'a> {
    pub(in crate::refactor) db: &'a VlieDatabase,
    pub(in crate::refactor) file: SourceFile,
    pub(in crate::refactor) root: &'a SyntaxNode,
}

impl Evaluation<'_> {
    /// The effects of evaluating the expression `node`.
    pub(in crate::refactor) fn of(&self, node: &SyntaxNode) -> Effects {
        let mut effects = Effects::NONE;
        let mut pending = vec![node.clone()];
        while let Some(node) = pending.pop() {
            // `p.Box` in `p.Box.size` reads nothing.
            if matches!(node.kind(), FIELD_ACCESS_EXPR | KT_DOT_EXPR) && self.names_type(&node) {
                continue;
            }
            effects |= self.own(&node);
            if effects.any(Effects::RUN) {
                break;
            }
            pending.extend(operands(&node));
        }
        effects
    }

    /// The effects of what a call evaluates before its arguments: the value
    /// it is called on, where `callee` names one.
    pub(in crate::refactor) fn of_callee(&self, callee: &SyntaxNode) -> Effects {
        if is_receiver(callee) {
            return self.of(callee);
        }
        match callee.kind() {
            NAME_EXPR | KT_NAME_EXPR | NAME_REF => match self.symbol(callee) {
                Some(DefKind::Function(_) | DefKind::Constructor(_) | DefKind::Type(_)) => {
                    Effects::NONE
                }
                None if self.names_script_function(callee) => Effects::NONE,
                _ => self.of(callee),
            },
            FIELD_ACCESS_EXPR | KT_DOT_EXPR => callee
                .first_child()
                .map_or(Effects::RUN, |receiver| self.of(&receiver)),
            // `f<A>` is the callee of `f<A>(..)`.
            KT_CALL_EXPR
                if callee.children().count() == 2
                    && callee
                        .last_child()
                        .is_some_and(|c| c.kind() == KT_TYPE_ARG_LIST) =>
            {
                callee
                    .first_child()
                    .map_or(Effects::RUN, |callee| self.of_callee(&callee))
            }
            _ => self.of(callee),
        }
    }

    /// Whether Kotlin compiles `later` only after `earlier`, whose evaluation
    /// has `effects`: `later` reads a name by a type that code before it has
    /// proven, as in `x.size` after `x!!` or `requireNotNull(x)`, and
    /// `earlier` holds that name.
    pub(in crate::refactor) fn relies_on(
        &self,
        later: &SyntaxNode,
        effects: Effects,
        earlier: impl IntoIterator<Item = SyntaxToken>,
    ) -> bool {
        // Code that always completes and calls nothing proves no type.
        if !effects.any(Effects::THROW.and(Effects::RUN))
            || !self.file.language(self.db).is_kotlin()
        {
            return false;
        }
        let source = self.file.content(self.db);
        let range = later.text_range();
        let narrowed: FxHashSet<&str> = crate::file_references(self.db, self.file)
            .smart_casts()
            .filter(|name| range.contains_range(*name))
            .map(|name| &source[name])
            .collect();
        !narrowed.is_empty()
            && earlier
                .into_iter()
                .any(|token| narrowed.contains(token.text()))
    }

    /// The effects `node` has besides those of its operands.
    fn own(&self, node: &SyntaxNode) -> Effects {
        match node.kind() {
            PAREN_EXPR
            | KT_PAREN_EXPR
            | LITERAL_EXPR
            | THIS_EXPR
            | KT_THIS_EXPR
            | SUPER_EXPR
            | KT_SUPER_EXPR
            | CLASS_LITERAL_EXPR
            | KT_ELVIS_EXPR
            | INSTANCEOF_EXPR
            | KT_IS_EXPR
            | LAMBDA_EXPR
            | KT_LAMBDA_EXPR
            | KT_ANONYMOUS_FUN_EXPR
            // Their operand has the effects.
            | KT_LABELED_EXPR
            | KT_ANNOTATED_EXPR => Effects::NONE,
            // `if (a) b else c`; a block can hold any statement.
            KT_IF_EXPR if node.children().all(|child| child.kind() != KT_BLOCK) => {
                self.primitives(node.first_child().as_slice())
            }
            TERNARY_EXPR => self.ternary(node),
            METHOD_REF_EXPR | KT_CALLABLE_REF => self.reference(node),
            KT_LITERAL_EXPR | KT_STRING_TEMPLATE_EXPR => self.template(node),
            NAME_EXPR | KT_NAME_EXPR => self.name(node),
            NAME_REF | KT_NAME_REF => self.name(node),
            FIELD_ACCESS_EXPR | KT_DOT_EXPR => self.member(node),
            KT_SAFE_ACCESS_EXPR => Effects::NONE,
            BINARY_EXPR | KT_BINARY_EXPR => self.binary(node),
            UNARY_EXPR | POSTFIX_EXPR | KT_UNARY_EXPR | KT_POSTFIX_EXPR => self.unary(node),
            ASSIGN_EXPR => self.assignment(node),
            CAST_EXPR => self.cast(node),
            KT_AS_EXPR if has_token(node, KT_AS_SAFE_KW) => Effects::NONE,
            KT_AS_EXPR | ARRAY_ACCESS_EXPR => Effects::THROW,
            _ => Effects::RUN,
        }
    }

    /// `x::m` reads `x` when it is a value, and Java checks it for null.
    fn reference(&self, node: &SyntaxNode) -> Effects {
        match node.first_child() {
            Some(receiver) if receiver.kind() == KT_NAME_REF => Effects::NONE,
            Some(receiver) if self.names_type(&receiver) => Effects::NONE,
            _ if node.kind() == METHOD_REF_EXPR => Effects::THROW,
            _ => Effects::NONE,
        }
    }

    /// A Kotlin string calls `toString` on each value it prints.
    fn template(&self, node: &SyntaxNode) -> Effects {
        let mut effects = Effects::NONE;
        for child in node.children_with_tokens() {
            match child {
                rowan::NodeOrToken::Node(node) => {
                    if !self.prints_plainly(node.text_range()) {
                        return Effects::RUN;
                    }
                }
                rowan::NodeOrToken::Token(token) if token.kind() == STRING_REF => {
                    // `$name`, whose name starts past the signs.
                    let range = token.text_range();
                    let name = TextSize::of(token.text().trim_start_matches('$'));
                    let range = TextRange::new(range.end() - name, range.end());
                    if !self.prints_plainly(range) {
                        return Effects::RUN;
                    }
                    effects |= self.reads(self.printed(range));
                }
                rowan::NodeOrToken::Token(_) => {}
            }
        }
        effects
    }

    /// What the entry `$name` of a string at `range` names. It is part of a
    /// token, so only the reference index knows.
    fn printed(&self, range: TextRange) -> Option<DefKind<'_>> {
        crate::file_references(self.db, self.file)
            .iter()
            .find(|(_, uses)| uses.iter().any(|(used, _)| *used == range))
            .map(|(symbol, _)| *symbol)
    }

    fn name(&self, node: &SyntaxNode) -> Effects {
        self.reads(self.symbol(node))
    }

    /// The member `node` reads through the value before the dot.
    fn member(&self, node: &SyntaxNode) -> Effects {
        let (Some(receiver), Some(member)) = (node.first_child(), node.last_child()) else {
            return Effects::RUN;
        };
        if node.kind() == FIELD_ACCESS_EXPR {
            let ty = self.ty(&receiver);
            if ty.is_some_and(|ty| matches!(ty.kind(self.db), TypeKind::Array(_))) {
                return Effects::THROW;
            }
        }
        let mut effects = self.name(&member);
        let known = matches!(
            receiver.kind(),
            THIS_EXPR | SUPER_EXPR | KT_THIS_EXPR | KT_SUPER_EXPR
        ) || self.names_type(&receiver)
            || node.kind() == KT_DOT_EXPR
                && self
                    .ty(&receiver)
                    .is_some_and(|ty| ty.nullability(self.db) == vlie_types::Nullability::NotNull);
        if !known {
            effects |= Effects::THROW;
        }
        effects
    }

    fn binary(&self, node: &SyntaxNode) -> Effects {
        let operands: Vec<_> = node.children().collect();
        let [left, right] = operands.as_slice() else {
            return Effects::RUN;
        };
        let operator = node
            .children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .find(|token| !token.kind().is_trivia())
            .map(|token| token.kind());
        let Some(operator) = operator else {
            return Effects::RUN;
        };
        if matches!(operator, EQ_EQ_EQ | BANG_EQ_EQ) {
            return Effects::NONE;
        }
        if matches!(operator, AMP_AMP | PIPE_PIPE) {
            return self.primitives(&operands);
        }
        let kotlin = node.kind() == KT_BINARY_EXPR;
        let both = |test: &dyn Fn(&SyntaxNode) -> bool| test(left) && test(right);
        if matches!(operator, EQ_EQ | BANG_EQ) {
            let null = |node: &SyntaxNode| node.text().to_string().trim() == "null";
            return if null(left) || null(right) {
                Effects::NONE
            } else if kotlin {
                // It calls `equals`.
                if both(&|n| self.is_plain(n)) {
                    Effects::NONE
                } else {
                    Effects::RUN
                }
            } else if both(&|n| self.ty(n).is_some_and(|ty| !primitive(self.db, ty))) {
                Effects::NONE
            } else {
                // It unboxes the other side of a primitive value.
                self.primitives(&operands)
            };
        }
        if both(&|n| self.ty(n).is_some_and(|ty| primitive(self.db, ty))) {
            return if matches!(operator, SLASH | PERCENT) && !nonzero_literal(right) {
                Effects::THROW
            } else {
                Effects::NONE
            };
        }
        if operator == PLUS && self.ty(node).is_some_and(|ty| is_string(self.db, ty)) {
            return if both(&|n| self.is_plain(n)) {
                Effects::NONE
            } else {
                Effects::RUN
            };
        }
        // Java unboxes the other operands. Kotlin calls an operator function.
        if kotlin { Effects::RUN } else { Effects::THROW }
    }

    /// Evaluating `operands` to primitive values, which throws where a null
    /// one is unboxed.
    fn primitives(&self, operands: &[SyntaxNode]) -> Effects {
        if operands.iter().all(|operand| self.is_primitive(operand)) {
            Effects::NONE
        } else {
            Effects::THROW
        }
    }

    /// `a ? b : c` unboxes `a`, and also `b` and `c` where they are numbers
    /// or booleans of two types (JLS 15.25).
    fn ternary(&self, node: &SyntaxNode) -> Effects {
        let operands: Vec<_> = node.children().collect();
        let [condition, left, right] = operands.as_slice() else {
            return Effects::RUN;
        };
        let mut effects = self.primitives(std::slice::from_ref(condition));
        let converts = |node| self.is_primitive(node) || self.unboxes(node);
        let alike = matches!(
            (self.ty(left), self.ty(right)),
            (Some(a), Some(b)) if a.kind(self.db) == b.kind(self.db)
        );
        if converts(left) && converts(right) && !alike {
            effects |= self.primitives(&operands[1..]);
        }
        effects
    }

    /// Whether the value of `node` can be a boxed primitive.
    fn unboxes(&self, node: &SyntaxNode) -> bool {
        self.ty(node).is_none_or(|ty| match ty.kind(self.db) {
            TypeKind::Applied { .. } => is_boxed(self.db, ty),
            TypeKind::Primitive(_) | TypeKind::Array(_) | TypeKind::Never => false,
            _ => true,
        })
    }

    fn unary(&self, node: &SyntaxNode) -> Effects {
        if has_token(node, PLUS_PLUS) || has_token(node, MINUS_MINUS) {
            let mut effects = self.write(node);
            // Java unboxes the value. Kotlin calls `inc` or `dec`.
            if !node.first_child().is_some_and(|n| self.is_primitive(&n)) {
                effects |= if matches!(node.kind(), KT_UNARY_EXPR | KT_POSTFIX_EXPR) {
                    Effects::RUN
                } else {
                    Effects::THROW
                };
            }
            return effects;
        }
        if has_token(node, BANG_BANG) {
            return Effects::THROW;
        }
        let operand = node.first_child().and_then(|operand| self.ty(&operand));
        match operand {
            Some(ty) if primitive(self.db, ty) => Effects::NONE,
            Some(_) if node.kind() == UNARY_EXPR => Effects::THROW,
            _ => Effects::RUN,
        }
    }

    /// A Java assignment, with the operator a compound one applies.
    fn assignment(&self, node: &SyntaxNode) -> Effects {
        let operands: Vec<_> = node.children().collect();
        let [target, value] = operands.as_slice() else {
            return Effects::RUN;
        };
        let mut effects = self.write(node);
        let string = |node| self.ty(node).is_some_and(|ty| is_string(self.db, ty));
        if has_token(node, EQ) {
            if self.is_primitive(target) {
                effects |= self.primitives(std::slice::from_ref(value));
            }
        } else if has_token(node, PLUS_EQ) && (string(target) || string(value)) {
            // It calls `toString` on what it joins.
            if !(self.is_plain(target) && self.is_plain(value)) {
                effects |= Effects::RUN;
            }
        } else {
            effects |= self.primitives(&operands);
            if (has_token(node, SLASH_EQ) || has_token(node, PERCENT_EQ)) && !nonzero_literal(value)
            {
                effects |= Effects::THROW;
            }
        }
        effects
    }

    /// A write to a local variable, or else to what other code can read.
    fn write(&self, node: &SyntaxNode) -> Effects {
        let target = node.first_child().map(strip_parens);
        let local = target
            .filter(|target| matches!(target.kind(), NAME_EXPR | KT_NAME_EXPR))
            .filter(|target| matches!(self.symbol(target), Some(DefKind::Local { .. })))
            .map(|target| self.name(&target));
        match local {
            Some(read) if read.any(Effects::LOCAL_READ) && !read.any(Effects::SHARED_READ) => {
                Effects::LOCAL_WRITE
            }
            _ => Effects::RUN,
        }
    }

    fn cast(&self, node: &SyntaxNode) -> Effects {
        let to_primitive = node.first_child().map(|ty| ty.kind()) == Some(PRIMITIVE_TYPE);
        let from_primitive = node
            .last_child()
            .and_then(|operand| self.ty(&operand))
            .is_some_and(|ty| primitive(self.db, ty));
        if to_primitive && from_primitive {
            Effects::NONE
        } else {
            Effects::THROW
        }
    }

    /// The effects of reading `symbol`.
    fn reads(&self, symbol: Option<DefKind<'_>>) -> Effects {
        match symbol {
            Some(symbol @ DefKind::Local { .. }) => self.local(&symbol),
            Some(DefKind::Type(_) | DefKind::Package(_)) => Effects::NONE,
            Some(DefKind::Field(member) | DefKind::Property(member)) => self.stored(member),
            _ => Effects::RUN,
        }
    }

    fn local(&self, symbol: &DefKind<'_>) -> Effects {
        let DefKind::Local {
            body_owner,
            binding,
        } = symbol
        else {
            return Effects::RUN;
        };
        if !self.file.language(self.db).is_kotlin() {
            // A lambda captures only a local that nothing writes.
            return Effects::LOCAL_READ;
        }
        let body = vlie_hir::function_body(self.db, *body_owner);
        let declaration = body
            .source_map
            .binding_source(*binding)
            .and_then(Option::as_ref)
            .and_then(|ptr| {
                ptr.node_in_file(self.root, vlie_hir::body_base_offset(self.db, *body_owner))
            });
        let Some(declaration) = declaration else {
            // The implicit `it` of a lambda has no declaration.
            return Effects::NONE;
        };
        let delegated = declaration
            .ancestors()
            .take_while(|node| !matches!(node.kind(), KT_BLOCK | KT_FUN_DECL))
            .filter(|node| node.kind() == KT_PROPERTY_DECL)
            .any(|node| node.children().any(|c| c.kind() == KT_PROPERTY_DELEGATE));
        if delegated {
            return Effects::RUN;
        }
        if !body
            .body
            .bindings
            .iter()
            .any(|(id, local)| id == *binding && local.is_mutable)
        {
            return Effects::NONE;
        }
        let home = deferred_body(&declaration);
        let escapes = crate::file_references(self.db, self.file)
            .of(symbol)
            .iter()
            .filter(|(_, kind)| *kind == ReferenceKind::Write)
            .any(|(range, _)| {
                let element = self.root.covering_element(*range);
                let node = match element {
                    rowan::NodeOrToken::Node(node) => Some(node),
                    rowan::NodeOrToken::Token(token) => token.parent(),
                };
                node.and_then(|node| deferred_body(&node)) != home
            });
        if escapes {
            Effects::SHARED_READ
        } else {
            Effects::LOCAL_READ
        }
    }

    /// The effects of reading a field or a property.
    fn stored(&self, member: MemberId<'_>) -> Effects {
        let db = self.db;
        let view = crate::navigation::symbol_view(db, self.file);
        let decl = crate::navigation::type_decl(db, view, member.owner);
        let Some(declared) = decl.member(db, member.index) else {
            return Effects::RUN;
        };
        match declared.kind {
            vlie_def::MemberDeclKind::EnumConstant => Effects::NONE,
            vlie_def::MemberDeclKind::Field { .. } => {
                if declared.modifiers.contains(Modifiers::FINAL) {
                    Effects::NONE
                } else {
                    Effects::SHARED_READ
                }
            }
            vlie_def::MemberDeclKind::Property { is_var, .. } => {
                let Some(property) = source_property(db, member) else {
                    return Effects::RUN;
                };
                let overridable = property
                    .modifiers
                    .contains(Modifiers::OPEN | Modifiers::ABSTRACT | Modifiers::OVERRIDE)
                    || decl.kind(db) == vlie_def::DeclKind::Interface;
                if property.has_getter || property.has_delegate || overridable {
                    Effects::RUN
                } else if property.modifiers.contains(Modifiers::LATEINIT) {
                    Effects::SHARED_READ.and(Effects::THROW)
                } else if is_var {
                    Effects::SHARED_READ
                } else {
                    Effects::NONE
                }
            }
            _ => Effects::RUN,
        }
    }

    fn symbol(&self, node: &SyntaxNode) -> Option<DefKind<'_>> {
        let at = significant_range(self.root, node.text_range()).start();
        crate::navigation::symbol_at(self.db, self.file, at)
    }

    /// Whether `callee`, which names no symbol, names a function that the
    /// script around it declares. No class has it for a member.
    fn names_script_function(&self, callee: &SyntaxNode) -> bool {
        self.file.language(self.db) == Language::KotlinScript
            && vlie_def::queries::item_tree(self.db, self.file)
                .items
                .iter()
                .any(|item| {
                    matches!(item, Item::Function(function)
                        if function.name.as_str()
                            == vlie_parser::identifier_name(callee.text().to_string().trim()))
                })
    }

    /// Whether the qualifier `node` names a class or a package, not a value.
    fn names_type(&self, node: &SyntaxNode) -> bool {
        let name = match node.kind() {
            NAME_EXPR | KT_NAME_EXPR => Some(node.clone()),
            FIELD_ACCESS_EXPR | KT_DOT_EXPR => node.last_child(),
            CLASS_TYPE | ARRAY_TYPE | PRIMITIVE_TYPE | KT_USER_TYPE => return true,
            _ => None,
        };
        name.is_some_and(|name| {
            matches!(
                self.symbol(&name),
                Some(DefKind::Type(_) | DefKind::Package(_))
            )
        })
    }

    /// The type of `node`. Parentheses have none of their own.
    fn ty(&self, node: &SyntaxNode) -> Option<Type<'_>> {
        self.type_at(strip_parens(node.clone()).text_range())
    }

    fn type_at(&self, range: TextRange) -> Option<Type<'_>> {
        let range = significant_range(self.root, range);
        crate::expression_types::expression_type(self.db, self.file, range)
    }

    /// Whether the value at `range` turns into text without running code of
    /// the workspace.
    fn prints_plainly(&self, range: TextRange) -> bool {
        self.type_at(range).is_some_and(|ty| {
            primitive(self.db, ty) || is_string(self.db, ty) || is_boxed(self.db, ty)
        })
    }

    /// Whether the value of `node` turns into text, or compares with `==`,
    /// without running code of the workspace.
    fn is_plain(&self, node: &SyntaxNode) -> bool {
        self.prints_plainly(strip_parens(node.clone()).text_range())
    }

    /// Whether the value of `node` is never null and needs no unboxing.
    pub(in crate::refactor) fn is_primitive(&self, node: &SyntaxNode) -> bool {
        self.ty(node).is_some_and(|ty| primitive(self.db, ty))
    }
}

/// The class of the value or the class before the dot of a call, where
/// `callee`, in the file that `evaluation` reads, writes one.
pub(in crate::refactor) fn receiver_class<'db>(
    db: &'db VlieDatabase,
    evaluation: &Evaluation<'_>,
    callee: &SyntaxNode,
) -> Option<TypeId<'db>> {
    let receiver = if is_receiver(callee) {
        callee.clone()
    } else {
        match callee.kind() {
            FIELD_ACCESS_EXPR | KT_DOT_EXPR | KT_SAFE_ACCESS_EXPR => callee.first_child()?,
            _ => return None,
        }
    };
    let (file, root) = (evaluation.file, evaluation.root);
    let start = significant_range(root, receiver.text_range()).start();
    match crate::navigation::symbol_at(db, file, start) {
        Some(DefKind::Type(class)) if evaluation.names_type(&receiver) => Some(class),
        _ => {
            let range = significant_range(root, strip_parens(receiver).text_range());
            let ty = crate::expression_types::expression_type(db, file, range)?;
            crate::implementation::class_of(db, ty)
        }
    }
}

/// Whether the callee of a Java call is the value it is made on:
/// `x.<A>f(..)` holds `x` itself, and `x.f(..)` holds `x.f`.
fn is_receiver(callee: &SyntaxNode) -> bool {
    callee.parent().is_some_and(|call| {
        call.kind() == CALL_EXPR && call.children().any(|c| c.kind() == TYPE_ARG_LIST)
    })
}

/// The expressions `node` evaluates to have its own value.
fn operands(node: &SyntaxNode) -> Vec<SyntaxNode> {
    match node.kind() {
        // Their bodies run later, if at all.
        LAMBDA_EXPR | KT_LAMBDA_EXPR | KT_ANONYMOUS_FUN_EXPR | CLASS_LITERAL_EXPR => Vec::new(),
        // The name after the dot is read with the access.
        FIELD_ACCESS_EXPR | KT_DOT_EXPR => node.first_child().into_iter().collect(),
        NAME_EXPR | KT_NAME_EXPR | NAME_REF | KT_NAME_REF => Vec::new(),
        METHOD_REF_EXPR | KT_CALLABLE_REF => node
            .first_child()
            .filter(|receiver| {
                receiver.kind() != KT_NAME_REF && super::is_expression(receiver.kind())
            })
            .into_iter()
            .collect(),
        KT_SAFE_ACCESS_EXPR => node.children().collect(),
        _ => node
            .children()
            .filter(|child| super::is_expression(child.kind()))
            .collect(),
    }
}

/// The expressions one of which gives the Kotlin expression `node` its value:
/// the branches of an `if`, a `when`, a `try` or a `?:`, or `node` itself.
pub(in crate::refactor) fn results(node: &SyntaxNode) -> Vec<SyntaxNode> {
    let mut results = Vec::new();
    let mut pending = vec![node.clone()];
    while let Some(node) = pending.pop() {
        match node.kind() {
            KT_PAREN_EXPR => pending.extend(node.first_child()),
            KT_BLOCK | KT_WHEN_ENTRY | KT_CATCH_CLAUSE | KT_LABELED_EXPR | KT_ANNOTATED_EXPR => {
                pending.extend(node.last_child());
            }
            KT_ELVIS_EXPR => pending.extend(node.children()),
            KT_IF_EXPR => pending.extend(node.children().skip(1)),
            KT_WHEN_EXPR | KT_TRY_EXPR => pending.extend(
                node.children()
                    .filter(|c| matches!(c.kind(), KT_WHEN_ENTRY | KT_BLOCK | KT_CATCH_CLAUSE)),
            ),
            _ => results.push(node),
        }
    }
    results
}

/// The tokens of `node` in the order of the text.
pub(in crate::refactor) fn tokens(node: &SyntaxNode) -> impl Iterator<Item = SyntaxToken> {
    node.descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
}

/// The lambda, function or class whose body `node` is written in directly.
fn deferred_body(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.ancestors().find(|node| {
        matches!(
            node.kind(),
            KT_LAMBDA_EXPR
                | KT_ANONYMOUS_FUN_EXPR
                | KT_FUN_DECL
                | KT_CLASS_BODY
                | KT_GETTER
                | KT_SETTER
        )
    })
}

fn source_property(db: &dyn Db, member: MemberId<'_>) -> Option<vlie_def::PropertyItem> {
    let DeclOrigin::Source(file) = member.owner.origin(db) else {
        return None;
    };
    let tree = vlie_def::queries::item_tree(db, db.lookup_file(file)?);
    let index = member.index as usize;
    match vlie_def::class_item_for_fqn(tree, &member.owner.fqn(db)) {
        Some(class) => match class.members.get(index)? {
            MemberItem::Property(property) => Some(property.clone()),
            _ => None,
        },
        None => match tree.items.get(index)? {
            vlie_def::Item::Property(property) => Some(property.clone()),
            _ => None,
        },
    }
}

pub(in crate::refactor) fn strip_parens(mut node: SyntaxNode) -> SyntaxNode {
    while matches!(node.kind(), PAREN_EXPR | KT_PAREN_EXPR) {
        let Some(inner) = node.first_child() else {
            break;
        };
        node = inner;
    }
    node
}

fn has_token(node: &SyntaxNode, kind: SyntaxKind) -> bool {
    node.children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .any(|token: SyntaxToken| token.kind() == kind)
}

fn nonzero_literal(node: &SyntaxNode) -> bool {
    let text = node.text().to_string();
    let text = text.trim();
    matches!(node.kind(), LITERAL_EXPR | KT_LITERAL_EXPR)
        && text.starts_with(|c: char| c.is_ascii_digit())
        && text.contains(|c: char| ('1'..='9').contains(&c))
        && !text.starts_with("0x")
        && !text.starts_with("0b")
}

fn named(db: &dyn Db, ty: Type<'_>, names: &[(&str, &str)]) -> bool {
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => {
            let name = base.fqn(db);
            name.class_path.len() == 1
                && names.iter().any(|(package, class)| {
                    name.package == *package && name.class_path[0] == *class
                })
        }
        _ => false,
    }
}

fn is_string(db: &dyn Db, ty: Type<'_>) -> bool {
    named(db, ty, &[("java.lang", "String"), ("kotlin", "String")])
}

fn is_boxed(db: &dyn Db, ty: Type<'_>) -> bool {
    named(
        db,
        ty,
        &[
            ("java.lang", "Boolean"),
            ("java.lang", "Byte"),
            ("java.lang", "Short"),
            ("java.lang", "Integer"),
            ("java.lang", "Long"),
            ("java.lang", "Float"),
            ("java.lang", "Double"),
            ("java.lang", "Character"),
        ],
    )
}
