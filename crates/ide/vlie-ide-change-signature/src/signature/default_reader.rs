// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reads a default argument expression that inference has typed in the
//! declaring class: the types and members it names, and its Java and Kotlin
//! text.

use std::sync::Arc;

use smol_str::{SmolStr, format_smolstr};
use vlie_core::JavaFeature;
use vlie_declaration_types::{MemberDecl, MemberDeclKind};
use vlie_hir_queries::{DefKind, DetachedBody, Expr, ExprId, InferenceResult, MemberId};
use vlie_item_tree::Modifiers;
use vlie_name_resolution::FileImportMap;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_syntax_kind::SyntaxKind::{self, *};
use vlie_type_model::{PrimitiveType, Type, TypeKind};

use super::clash::class_constructors;
use super::default_expr::{Part, applied, as_primitive, refused};
use super::default_kotlin::KotlinDefault;
use super::family::FamilyMember;
use crate::navigation::{header_name, type_decl};
use crate::refactor::change_signature::Refusal;

/// The identifiers of a dotted name, without the comments around them.
pub(super) fn dotted(node: &SyntaxNode) -> Vec<SmolStr> {
    node.descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|token| token.kind() == IDENT)
        .map(|token| SmolStr::new(token.text()))
        .collect()
}

/// Whether `member` is a value of its class and not of an instance: a
/// `static` field or an enum constant.
fn is_static_value(member: &MemberDecl) -> bool {
    match member.kind {
        MemberDeclKind::Field { .. } => member.modifiers.contains(Modifiers::STATIC),
        MemberDeclKind::EnumConstant => true,
        _ => false,
    }
}

/// The names that `node` declares itself, such as a lambda's parameters, or
/// `None` where one is declared again in its own scope.
fn declared_names(node: &SyntaxNode) -> Option<Vec<SmolStr>> {
    let mut found: Vec<(SyntaxNode, SmolStr)> = Vec::new();
    for declaration in node
        .descendants()
        .filter(|n| matches!(n.kind(), PARAM | DECLARATOR | TYPE_PATTERN))
    {
        let Some(name) = header_name(&declaration).filter(|name| name.text() != "_") else {
            continue;
        };
        // A parameter is known in its lambda, any other variable at most in
        // the block around it.
        let scope = declaration
            .ancestors()
            .find(|n| matches!(n.kind(), LAMBDA_EXPR | BLOCK) || n == node)
            .unwrap_or_else(|| node.clone());
        let again = found.iter().any(|(outer, other)| {
            other == name.text()
                && (outer.text_range().contains_range(scope.text_range())
                    || scope.text_range().contains_range(outer.text_range()))
        });
        if again {
            return None;
        }
        found.push((scope, SmolStr::new(name.text())));
    }
    Some(found.into_iter().map(|(_, name)| name).collect())
}

/// What a call or field access is on.
enum Qualifier<'db> {
    Class(TypeId<'db>),
    Value(SyntaxNode),
}

/// Collects the text of a typed expression and what it names.
pub(super) struct Reader<'a, 'db> {
    pub(super) db: &'db dyn Db,
    pub(super) primary: &'a FamilyMember<'db>,
    pub(super) fim: Arc<FileImportMap<'db>>,
    lowered: &'a DetachedBody<'db>,
    types: &'a InferenceResult<'db>,
    /// What is wrong with the expression as a whole, which says more than
    /// that a part of it means nothing.
    error: Option<Refusal>,
    pub(super) parts: Vec<Part<'db>>,
    pub(super) members: Vec<MemberId<'db>>,
    pub(super) features: Vec<JavaFeature>,
    pub(super) declared: Vec<SmolStr>,
}

impl<'a, 'db> Reader<'a, 'db> {
    pub(super) fn new(
        db: &'db dyn Db,
        primary: &'a FamilyMember<'db>,
        lowered: &'a DetachedBody<'db>,
        types: &'a InferenceResult<'db>,
        error: Option<Refusal>,
    ) -> Self {
        Self {
            db,
            primary,
            fim: vlie_name_resolution::file_import_map(db, primary.file),
            lowered,
            types,
            error,
            parts: Vec::new(),
            members: Vec::new(),
            features: Vec::new(),
            declared: Vec::new(),
        }
    }

    /// Reads the whole expression `node`.
    pub(super) fn read(&mut self, node: &SyntaxNode) -> Result<KotlinDefault<'db>, Refusal> {
        self.declared = declared_names(node).ok_or_else(|| self.unchecked(node))?;
        let kotlin = self.expr(node)?;
        match self.error.take() {
            Some(error) => Err(error),
            None => Ok(kotlin),
        }
    }

    fn text(&mut self, text: &str) {
        self.parts.push(Part::Text(SmolStr::new(text)));
    }

    /// Reads the space and comments that `node` starts with.
    fn lead(&mut self, node: &SyntaxNode) {
        for token in node
            .descendants_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .take_while(|token| token.kind().is_trivia())
        {
            self.text(token.text());
        }
    }

    /// Reads the parts of `node`, `child` reading each child node.
    fn each(
        &mut self,
        node: &SyntaxNode,
        mut child: impl FnMut(&mut Self, &SyntaxNode) -> Result<(), Refusal>,
    ) -> Result<(), Refusal> {
        for part in node.children_with_tokens() {
            match part {
                rowan::NodeOrToken::Token(token) => self.text(token.text()),
                rowan::NodeOrToken::Node(node) => child(self, &node)?,
            }
        }
        Ok(())
    }

    /// Reads the expressions in `node`.
    fn operands(&mut self, node: &SyntaxNode) -> Result<Vec<KotlinDefault<'db>>, Refusal> {
        let mut operands = Vec::new();
        self.each(node, |reader, child| {
            operands.push(reader.expr(child)?);
            Ok(())
        })?;
        Ok(operands)
    }

    /// The expression that `node` was lowered to, for one in parentheses the
    /// expression in them.
    fn id(&self, node: &SyntaxNode) -> Option<ExprId<'db>> {
        let inner = std::iter::successors(Some(node.clone()), |n| {
            (n.kind() == PAREN_EXPR).then(|| n.first_child()).flatten()
        })
        .last()?;
        let source_map = &self.lowered.body.source_map;
        source_map.expr_for_node(&inner, rowan::TextSize::default())
    }

    pub(super) fn ty(&self, node: &SyntaxNode) -> Option<Type<'db>> {
        self.types.expr_types.get(self.id(node)?)
    }

    fn primitive(&self, node: &SyntaxNode) -> Option<PrimitiveType> {
        self.ty(node).and_then(|ty| as_primitive(self.db, ty))
    }

    /// Reads `node`, a part of the expression in any place of it.
    fn expr(&mut self, node: &SyntaxNode) -> Result<KotlinDefault<'db>, Refusal> {
        // A class or package before a `.` is no value and has no type; its
        // member is read without coming here.
        let is_known = if self.class_of(node).is_some() {
            node.parent()
                .is_some_and(|parent| matches!(parent.kind(), METHOD_REF_EXPR | CLASS_LITERAL_EXPR))
        } else {
            // `name` says what to do about a name that means nothing.
            let means_nothing = node.kind() == NAME_EXPR
                && !self.is_own_variable(node)
                && self.field_read(node).is_none();
            means_nothing || self.ty(node).is_none_or(|ty| !ty.has_error(self.db))
        };
        if !is_known {
            return Err(self.unchecked(node));
        }
        match node.kind() {
            LITERAL_EXPR => self.literal(node),
            PAREN_EXPR => Ok(KotlinDefault::Paren(Box::new(self.only(node)?))),
            UNARY_EXPR | POSTFIX_EXPR => self.unary(node),
            BINARY_EXPR => self.binary(node),
            CAST_EXPR => self.cast(node),
            NEW_EXPR => self.creation(node),
            FIELD_ACCESS_EXPR => self.field_access(node),
            NAME_EXPR => self.name(node),
            CALL_EXPR => self.call(node),
            METHOD_REF_EXPR => self.reference(node),
            CLASS_TYPE | PRIMITIVE_TYPE | ARRAY_TYPE => {
                self.type_node(node)?;
                Ok(KotlinDefault::Untranslatable)
            }
            INSTANCEOF_EXPR => {
                self.type_test(node)?;
                self.java(node)
            }
            ASSIGN_EXPR if self.changes_own_variable(node) => Err(self.unchecked(node)),
            BLOCK if !is_straight(node) => Err(self.unchecked(node)),
            TERNARY_EXPR | ARRAY_ACCESS_EXPR | ASSIGN_EXPR | NEW_ARRAY_EXPR | ARRAY_INIT_EXPR
            | CLASS_LITERAL_EXPR | LAMBDA_EXPR | PARAM_LIST | PARAM | MODIFIER_LIST | NAME
            | BLOCK | EXPR_STMT | LOCAL_VAR_DECL | DECLARATOR | RETURN_STMT | THROW_STMT
            | TYPE_PATTERN | UNNAMED_PATTERN | TYPE_ARG_LIST | TYPE_ARG | WILDCARD_TYPE
            | VAR_TYPE | DIMENSIONS => self.java(node),
            _ => Err(self.unchecked(node)),
        }
    }

    /// Reads a node that has no Kotlin form.
    fn java(&mut self, node: &SyntaxNode) -> Result<KotlinDefault<'db>, Refusal> {
        self.each(node, |reader, child| reader.expr(child).map(|_| ()))?;
        Ok(KotlinDefault::Untranslatable)
    }

    /// Reads `node`, which has one expression in it.
    fn only(&mut self, node: &SyntaxNode) -> Result<KotlinDefault<'db>, Refusal> {
        let inner = self.operands(node)?.pop();
        inner.ok_or_else(|| self.unchecked(node))
    }

    pub(super) fn unchecked(&self, node: &SyntaxNode) -> Refusal {
        self.error.clone().unwrap_or_else(|| {
            refused(format_smolstr!(
                "default expression `{}` can't be checked; write a constant, a static field or \
                 call, or a constructor call",
                node.text().to_string().trim()
            ))
        })
    }

    fn literal(&mut self, node: &SyntaxNode) -> Result<KotlinDefault<'db>, Refusal> {
        let token = first_word(node).ok_or(Refusal::SyntaxError)?;
        self.lead(node);
        self.text(token.text());
        // The magnitude of the smallest number is no number without its minus.
        let negated = node
            .parent()
            .is_some_and(|parent| parent.kind() == UNARY_EXPR && operator(&parent) == MINUS);
        KotlinDefault::literal(token.kind(), token.text())
            .filter(|value| negated || token.text().starts_with('0') || !value.is_smallest())
            .ok_or_else(|| {
                refused(format_smolstr!(
                    "the literal `{}` is out of range",
                    token.text()
                ))
            })
    }

    fn unary(&mut self, node: &SyntaxNode) -> Result<KotlinDefault<'db>, Refusal> {
        let operator = operator(node);
        let changes = matches!(operator, PLUS_PLUS | MINUS_MINUS) || node.kind() == POSTFIX_EXPR;
        if changes && self.changes_own_variable(node) {
            return Err(self.unchecked(node));
        }
        let inner = self.only(node)?;
        Ok(if changes {
            KotlinDefault::Untranslatable
        } else {
            inner.prefixed(operator)
        })
    }

    /// Whether `node` assigns to a variable that the expression declares,
    /// which a lambda in it could then not capture.
    fn changes_own_variable(&self, node: &SyntaxNode) -> bool {
        node.first_child()
            .is_none_or(|target| self.is_own_variable(&target))
    }

    /// Whether `node` reads a variable that the expression declares. No other
    /// variable is in its scope.
    fn is_own_variable(&self, node: &SyntaxNode) -> bool {
        let Some(id) = self.id(node) else {
            return false;
        };
        matches!(self.lowered.body.body.exprs[id], Expr::LocalRef(_))
            || self
                .types
                .path_resolutions
                .get(id)
                .is_some_and(|found| matches!(found.kind, DefKind::Local { .. }))
    }

    fn binary(&mut self, node: &SyntaxNode) -> Result<KotlinDefault<'db>, Refusal> {
        use PrimitiveType::{Boolean, Int, Long};
        let operator = operator(node);
        let sides: Vec<SyntaxNode> = node.children().collect();
        let operands = self.operands(node)?;
        let (Ok([left, right]), [first, second]) = (
            <[KotlinDefault<'db>; 2]>::try_from(operands),
            sides.as_slice(),
        ) else {
            return Err(self.unchecked(node));
        };
        let ty = self.ty(node);
        let kinds = (self.primitive(first), self.primitive(second));
        let Some(result) = ty.and_then(|ty| as_primitive(self.db, ty)) else {
            // Kotlin's `+` makes a string only of a string on the left.
            let from_string = operator == PLUS
                && self
                    .ty(first)
                    .zip(ty)
                    .is_some_and(|(left, sum)| left.kind(self.db) == sum.kind(self.db));
            return Ok(if from_string {
                left.combined("+", right)
            } else {
                KotlinDefault::Untranslatable
            });
        };
        // Kotlin has these operators for operands of one type.
        let shared = match operator {
            PLUS => Some("+"),
            MINUS => Some("-"),
            STAR => Some("*"),
            SLASH => Some("/"),
            PERCENT => Some("%"),
            AMP_AMP => Some("&&"),
            PIPE_PIPE => Some("||"),
            _ => None,
        };
        Ok(match shared {
            Some(operator)
                if kinds == (Some(result), Some(result))
                    && matches!(result, Boolean | Int | Long) =>
            {
                left.combined(operator, right).typed(result)
            }
            _ => KotlinDefault::Untranslatable,
        })
    }

    fn cast(&mut self, node: &SyntaxNode) -> Result<KotlinDefault<'db>, Refusal> {
        let value = node.last_child().ok_or_else(|| self.unchecked(node))?;
        let inner = self.operands(node)?.pop();
        let inner = inner.ok_or_else(|| self.unchecked(node))?;
        let numeric = |ty: Option<PrimitiveType>| ty.filter(|&ty| ty != PrimitiveType::Boolean);
        Ok(
            match (
                numeric(self.primitive(&value)),
                numeric(self.primitive(node)),
            ) {
                (Some(from), Some(to)) => inner.cast(from, to),
                _ => KotlinDefault::Untranslatable,
            },
        )
    }

    /// Notes what the `instanceof` at `node` asks of a release for the types
    /// in it. No release has one of a primitive type without preview.
    fn type_test(&mut self, node: &SyntaxNode) -> Result<(), Refusal> {
        let operand = node.first_child();
        let tested = node.descendants().skip(1).any(|n| {
            n.kind() == PRIMITIVE_TYPE && n.parent().is_some_and(|p| p.kind() != ARRAY_TYPE)
        });
        if tested || operand.is_none_or(|operand| self.primitive(&operand).is_some()) {
            return Err(self.unchecked(node));
        }
        let test = self.id(node).ok_or_else(|| self.unchecked(node))?;
        let body = &self.lowered.body.body;
        let view = self.primary.view;
        match vlie_inference_bodies::tests_castable_type(self.db, view, body, self.types, test) {
            Some(true) => {}
            Some(false) => {
                return Err(refused(format_smolstr!(
                    "default expression `{}` doesn't compile: the value can't have that type",
                    node.text()
                )));
            }
            None => return Err(self.unchecked(node)),
        }
        if vlie_inference_bodies::tests_non_reifiable_type(self.db, body, self.types, test) {
            self.features.push(JavaFeature::ReifiableTypesInstanceof);
        }
        if vlie_inference_bodies::tests_unconditional_pattern(self.db, view, body, self.types, test)
        {
            self.features
                .push(JavaFeature::UnconditionalInstanceofPattern);
        }
        Ok(())
    }

    /// Reads a type, which each caller writes for itself.
    fn type_node(&mut self, node: &SyntaxNode) -> Result<Type<'db>, Refusal> {
        let written = vlie_item_tree::java_type_ref(node);
        let ty = vlie_inference_bodies::resolve_type_ref_with_owner(
            self.db,
            &self.fim,
            &written,
            Some(self.primary.owner),
        );
        if ty.has_error(self.db) || matches!(ty.kind(self.db), TypeKind::Error) {
            return Err(refused(format_smolstr!(
                "default expression type `{}` does not resolve",
                node.text().to_string().trim()
            )));
        }
        self.lead(node);
        self.parts.push(Part::Type(ty));
        if is_diamond(node) {
            self.text("<>");
        }
        Ok(ty)
    }

    fn creation(&mut self, node: &SyntaxNode) -> Result<KotlinDefault<'db>, Refusal> {
        let db = self.db;
        let mut created = None;
        let mut args = Vec::new();
        let mut list = None;
        self.each(node, |reader, child| match child.kind() {
            CLASS_TYPE => {
                created = Some((reader.type_node(child)?, is_diamond(child)));
                Ok(())
            }
            ARG_LIST => {
                args = reader.operands(child)?;
                list = Some(child.clone());
                Ok(())
            }
            _ => Err(reader.unchecked(child)),
        })?;
        let ((created, diamond), list) = created.zip(list).ok_or_else(|| self.unchecked(node))?;
        let TypeKind::Applied {
            base,
            args: type_args,
            ..
        } = created.kind(db)
        else {
            return Err(self.unchecked(node));
        };
        let class = type_decl(db, self.primary.view, *base);
        let needs_outer = base.fqn(db).class_path.len() > 1
            && !class.modifiers(db).contains(Modifiers::STATIC)
            && class.kind(db) == vlie_declaration_types::DeclKind::Class
            && matches!(base.origin(db), DeclOrigin::Source(_));
        if needs_outer {
            return Err(refused(format_smolstr!(
                "default expression `{}` can't create an instance of the class",
                node.text().to_string().trim()
            )));
        }
        let called = self
            .id(node)
            .and_then(|id| self.types.constructor_resolution(id))
            .map(|found| found.kind);
        match called {
            Some(DefKind::Constructor(member) | DefKind::Function(member)) => {
                self.pass(member, &mut args, &list);
            }
            _ if self.has_own_constructor(*base) => return Err(self.unchecked(node)),
            _ => {}
        }
        let raw = !diamond && type_args.is_empty() && !class.type_params(db).is_empty();
        Ok(if raw {
            KotlinDefault::Untranslatable
        } else {
            KotlinDefault::Creation { ty: created, args }
        })
    }

    /// Notes the call of `member` with `args`, whose parameters decide how
    /// Kotlin writes them.
    fn pass(&mut self, member: MemberId<'db>, args: &mut [KotlinDefault<'db>], list: &SyntaxNode) {
        self.members.push(member);
        let parameters = self.parameters(member);
        // A variable-arity call passes its last arguments one by one.
        if parameters.len() == args.len() && list.children().count() == args.len() {
            for (arg, parameter) in args.iter_mut().zip(parameters) {
                arg.convert_to(parameter.and_then(|ty| as_primitive(self.db, ty)));
            }
        }
    }

    fn declaration(&self, member: MemberId<'db>) -> Option<MemberDecl> {
        type_decl(self.db, self.primary.view, member.owner).member(self.db, member.index)
    }

    /// The field that `node`, a name or an access, reads.
    fn field_read(&self, node: &SyntaxNode) -> Option<MemberId<'db>> {
        let id = self.id(node)?;
        let types = self.types;
        let found = types
            .field_resolutions
            .get(id)
            .or_else(|| types.path_resolutions.get(id))?;
        match found.kind {
            DefKind::Field(member) | DefKind::Property(member) => Some(member),
            _ => None,
        }
    }

    /// The class that `node` names, where it is no value.
    fn class_of(&self, node: &SyntaxNode) -> Option<TypeId<'db>> {
        if !matches!(node.kind(), NAME_EXPR | FIELD_ACCESS_EXPR)
            || self.is_own_variable(node)
            || self.field_read(node).is_some()
        {
            return None;
        }
        self.id(node)
            .and_then(|id| self.types.named_type(id))
            .or_else(|| self.class_named(node))
    }

    fn qualifier(&self, node: &SyntaxNode) -> Qualifier<'db> {
        match self.class_of(node) {
            Some(class) => Qualifier::Class(class),
            None => Qualifier::Value(node.clone()),
        }
    }

    /// A name by itself: a variable the expression declares, a static field,
    /// which a caller qualifies, or a class.
    fn name(&mut self, node: &SyntaxNode) -> Result<KotlinDefault<'db>, Refusal> {
        let name = dotted(node).pop().ok_or_else(|| self.unchecked(node))?;
        if self.is_own_variable(node) {
            self.lead(node);
            self.text(&name);
            return Ok(KotlinDefault::Untranslatable);
        }
        if let Some(field) = self.field_read(node)
            && let Some(declared) = self.declaration(field)
            && is_static_value(&declared)
        {
            self.lead(node);
            self.parts.push(Part::Type(applied(self.db, field.owner)));
            self.text(".");
            self.text(&name);
            return Ok(self.field(field, &name, node));
        }
        if let Some(class) = self.class_of(node) {
            self.lead(node);
            self.parts.push(Part::Type(applied(self.db, class)));
            return Ok(KotlinDefault::Untranslatable);
        }
        Err(refused(format_smolstr!(
            "default expression name `{name}` is no static field of `{}`; qualify it with its \
             class",
            self.primary.owner.fqn(self.db).class_path.join(".")
        )))
    }

    fn field(&mut self, field: MemberId<'db>, name: &str, node: &SyntaxNode) -> KotlinDefault<'db> {
        self.members.push(field);
        KotlinDefault::Field {
            owner: field.owner,
            name: SmolStr::new(name),
        }
        .typed_as(self.primitive(node))
    }

    fn field_access(&mut self, node: &SyntaxNode) -> Result<KotlinDefault<'db>, Refusal> {
        // `p.C` in `p.C.F` is a class, not a field of `p`.
        if let Some(class) = self.class_of(node) {
            self.lead(node);
            self.parts.push(Part::Type(applied(self.db, class)));
            return Ok(KotlinDefault::Untranslatable);
        }
        let (Some(receiver), Some(name)) = (node.first_child(), node.last_child()) else {
            return Err(self.unchecked(node));
        };
        let name = dotted(&name).pop().ok_or_else(|| self.unchecked(node))?;
        let field = self.field_read(node);
        match self.qualifier(&receiver) {
            Qualifier::Class(class) => {
                let Some(field) = field.filter(|&field| {
                    self.declaration(field)
                        .is_some_and(|found| is_static_value(&found))
                }) else {
                    return Err(refused(format_smolstr!(
                        "`{}` has no static field `{name}`",
                        receiver.text().to_string().trim()
                    )));
                };
                self.lead(node);
                self.parts.push(Part::Type(applied(self.db, class)));
                self.text(".");
                self.text(&name);
                Ok(self.field(field, &name, node))
            }
            Qualifier::Value(receiver) => {
                let of_array = self
                    .ty(&receiver)
                    .is_some_and(|ty| matches!(ty.kind(self.db), TypeKind::Array(_)));
                self.expr(&receiver)?;
                self.text(".");
                self.text(&name);
                match field {
                    Some(field) => self.members.push(field),
                    None if of_array => {}
                    None => return Err(self.unchecked(node)),
                }
                Ok(KotlinDefault::Untranslatable)
            }
        }
    }

    /// A call of a static method, or of a method of a value.
    fn call(&mut self, node: &SyntaxNode) -> Result<KotlinDefault<'db>, Refusal> {
        let db = self.db;
        let (Some(callee), Some(list)) = (
            node.first_child(),
            node.children().find(|c| c.kind() == ARG_LIST),
        ) else {
            return Err(self.unchecked(node));
        };
        // `T.<A>of(1)` has the type arguments and the name beside the class.
        let explicit = node.children().find(|c| c.kind() == TYPE_ARG_LIST);
        let (receiver, name) = match (callee.kind(), &explicit) {
            (_, Some(_)) => (
                Some(callee.clone()),
                node.children()
                    .find(|c| matches!(c.kind(), NAME_REF | NAME) && *c != callee),
            ),
            (FIELD_ACCESS_EXPR, None) => (callee.first_child(), callee.last_child()),
            _ => (None, Some(callee)),
        };
        let name = name
            .and_then(|name| dotted(&name).pop())
            .ok_or_else(|| self.unchecked(node))?;
        let resolved = self
            .id(node)
            .and_then(|id| self.types.call_resolutions.get(id))
            .map(|found| found.kind);
        let Some(DefKind::Function(member)) = resolved else {
            return Err(self.unchecked(node));
        };
        let is_static = self
            .declaration(member)
            .is_some_and(|found| found.modifiers.contains(Modifiers::STATIC));
        let class = match receiver.map(|receiver| self.qualifier(&receiver)) {
            Some(Qualifier::Value(receiver)) => {
                self.expr(&receiver)?;
                None
            }
            Some(Qualifier::Class(class)) => Some(class),
            None => Some(self.declaring_class(member)),
        };
        if let Some(class) = class {
            if !is_static {
                return Err(refused(format_smolstr!(
                    "`{}` has no static method `{name}`",
                    class.fqn(db).class_path.join(".")
                )));
            }
            self.lead(node);
            self.parts.push(Part::Type(applied(db, class)));
        }
        self.text(".");
        if let Some(explicit) = &explicit {
            self.java(explicit)?;
        }
        self.text(&name);
        let mut args = self.operands(&list)?;
        self.pass(member, &mut args, &list);
        Ok(match class.filter(|_| explicit.is_none()) {
            Some(owner) => KotlinDefault::Call { owner, name, args }.typed_as(self.primitive(node)),
            None => KotlinDefault::Untranslatable,
        })
    }

    /// The class to name before a static method that stands by itself: the
    /// declaring class where that inherits it, as a caller may not reach the
    /// class above.
    fn declaring_class(&self, member: MemberId<'db>) -> TypeId<'db> {
        let (db, view, owner) = (self.db, self.primary.view, self.primary.owner);
        let inherits = !type_decl(db, view, member.owner)
            .kind(db)
            .is_interface_like()
            && crate::implementation::all_supertypes(db, view, owner).contains(&member.owner);
        if inherits { owner } else { member.owner }
    }

    /// A method reference, on a class or on a value.
    fn reference(&mut self, node: &SyntaxNode) -> Result<KotlinDefault<'db>, Refusal> {
        let referenced = self
            .id(node)
            .and_then(|id| self.types.method_ref_resolution(id))
            .map(|found| found.kind);
        let start = self.parts.len();
        let receiver = node.first_child();
        self.each(node, |reader, child| {
            if matches!(child.kind(), NAME | NAME_REF) && Some(child) != receiver.as_ref() {
                reader.text(&child.text().to_string());
                return Ok(());
            }
            reader.expr(child).map(|_| ())
        })?;
        match referenced {
            Some(DefKind::Function(member) | DefKind::Constructor(member)) => {
                self.members.push(member);
            }
            _ => {
                let creates = node.children_with_tokens().any(|c| c.kind() == NEW_KW);
                let created = self.parts[start..].iter().find_map(|part| match part {
                    Part::Type(ty) => Some(ty.kind(self.db)),
                    Part::Text(_) => None,
                });
                let known = match created {
                    Some(TypeKind::Array(_)) => true,
                    Some(TypeKind::Applied { base, .. }) => !self.has_own_constructor(*base),
                    _ => false,
                };
                if !creates || !known {
                    return Err(self.unchecked(node));
                }
            }
        }
        Ok(KotlinDefault::Untranslatable)
    }

    /// Whether `class` declares a constructor. Nothing resolves to that of
    /// one that doesn't.
    fn has_own_constructor(&self, class: TypeId<'db>) -> bool {
        !class_constructors(self.db, self.primary.view, class).is_empty()
    }
}

/// Whether the statements of `block` run one after another to the last, so
/// that each is reached, each variable has its value, and only the last can
/// leave.
fn is_straight(block: &SyntaxNode) -> bool {
    let statements: Vec<SyntaxNode> = block.children().collect();
    statements
        .iter()
        .enumerate()
        .all(|(index, statement)| match statement.kind() {
            EXPR_STMT => true,
            LOCAL_VAR_DECL => statement
                .children()
                .filter(|c| c.kind() == DECLARATOR)
                .all(|declarator| declarator.children_with_tokens().any(|c| c.kind() == EQ)),
            RETURN_STMT | THROW_STMT => index + 1 == statements.len(),
            _ => false,
        })
}

fn is_diamond(class: &SyntaxNode) -> bool {
    class
        .children()
        .find(|c| c.kind() == TYPE_ARG_LIST)
        .is_some_and(|list| list.children().next().is_none())
}

/// The operator token of a unary or binary expression.
pub(super) fn operator(node: &SyntaxNode) -> SyntaxKind {
    node.children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .find(|token| !token.kind().is_trivia())
        .map_or(ERROR, |token| token.kind())
}

/// The type of an operation on `a` and `b` (JLS 5.6).
pub(super) fn promoted(a: PrimitiveType, b: PrimitiveType) -> PrimitiveType {
    use PrimitiveType::{Double, Float, Int, Long};
    [Double, Float, Long]
        .into_iter()
        .find(|&wide| a == wide || b == wide)
        .unwrap_or(Int)
}

/// The first token of `node` that is no space or comment.
pub(super) fn first_word(node: &SyntaxNode) -> Option<vlie_parse_queries::SyntaxToken> {
    node.descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .find(|token| !token.kind().is_trivia())
}
