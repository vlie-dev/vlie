// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Collect semantic type observations directly from body inference, with the
//! file source maps translating the bodies' local offsets. No type printer
//! or displayed diagnostic participates in the comparison.

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_core::type_record::{
    SemanticArgument, SemanticShape, SemanticType, TypeCoordinates, TypeNullability, TypeRecord,
    TypeRole, TypeSourceRange, TypeVariance,
};
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{
    BinaryOp, BindingId, Body, CompoundAssignOperator, DefKind, Expr, ExprId, FunctionLoc,
    LiteralKind, Pat, PatId, Stmt, UnaryOp,
};
use vlie_salsa::{Db, DeclOrigin, SourceFile};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

/// Collect all available attributed types in a file under its actual
/// compilation configuration. The returned values own their data, so no
/// syntax node or inference handle outlives the database read.
pub fn collect_file(db: &dyn Db, source: SourceFile, file: String, text: &str) -> Vec<TypeRecord> {
    let mut functions = vlie_hir_queries::file_functions(db, source);
    functions.extend(vlie_hir_queries::file_field_initializers(db, source));
    functions.extend(vlie_hir_queries::file_annotation_bodies(db, source));
    let mut records = Vec::new();
    let tokens = vlie_parse_queries::queries::lexed(db, source);
    let significant_tokens = tokens
        .tokens()
        .iter()
        .zip(tokens.offsets())
        .filter_map(|(token, &start)| {
            (!token.kind.is_trivia() && token.len != 0).then_some((
                start,
                start + token.len,
                token.kind,
            ))
        })
        .collect();
    let collector = Collector {
        db,
        view: ClassViewKey::of_file(db, source.file_id(db)),
        source,
        language: source.language(db),
        file,
        coordinates: TypeCoordinates::new(text),
        text,
        significant_tokens,
    };
    for function in functions {
        db.unwind_if_revision_cancelled();
        collector.collect_body(function, &mut records);
    }
    records.sort();
    records.dedup();
    records
}

struct Collector<'a, 'db> {
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    source: SourceFile,
    language: Language,
    file: String,
    coordinates: TypeCoordinates<'a>,
    text: &'a str,
    significant_tokens: Vec<(u32, u32, SyntaxKind)>,
}

impl<'db> Collector<'_, 'db> {
    fn collect_body(&self, function: FunctionLoc<'db>, out: &mut Vec<TypeRecord>) {
        let db = self.db;
        let bwsm = vlie_hir_queries::function_body(db, function);
        let body = &bwsm.body;
        let source = &bwsm.source_map;
        let base = vlie_hir_queries::body_base_offset(db, function);
        let inferred =
            vlie_inference_context::walk_query_hooks::body_inference_with_facts(db, function);
        let result = &inferred.result;
        let facts = &inferred.facts;
        // FIR gives the synthetic SAM conversion its own type. The source
        // anonymous function has its written function type and no SAM
        // expected-type observation; the selected argument target remains
        // available to lowering through the conversion facts.
        let anonymous_sam_targets: rustc_hash::FxHashSet<_> = facts
            .coercions()
            .iter()
            .filter(|(expr, coercion)| {
                self.language.is_kotlin()
                    && coercion.kind == vlie_inference_context::state::CoercionKind::SamConversion
                    && bwsm.is_function_expression(*expr)
            })
            .map(|(expr, coercion)| (*expr, coercion.to))
            .collect();
        let local_functions: rustc_hash::FxHashSet<_> = body
            .stmts
            .iter()
            .filter_map(|(_, stmt)| {
                let Stmt::Let {
                    pat,
                    initializer: Some(lambda),
                    ..
                } = stmt
                else {
                    return None;
                };
                if !source.is_local_fun(lambda) {
                    return None;
                }
                let Pat::Bind { binding, .. } = body.pats[*pat] else {
                    return None;
                };
                let name = source.binding_name_range_at(binding, base)?;
                source
                    .expr_range_at(*lambda, base)
                    .contains_range(name)
                    .then_some(*lambda)
            })
            .collect();
        let unit_bodies: rustc_hash::FxHashSet<_> = body
            .exprs
            .iter()
            .filter_map(|(id, expr)| match expr {
                Expr::Lambda { body, .. } if result.discards_lambda_value(id) => Some(*body),
                _ => None,
            })
            .collect();
        let mut synthetic_values = rustc_hash::FxHashSet::default();
        // Raw FIR flattens a plus tree composed solely of string templates
        // into one string concatenation. Its leaves still have real source,
        // while intermediate plus expressions and their call facts do not.
        // HIR allocates the binary operands before their parent.
        let mut string_parts = rustc_hash::FxHashSet::default();
        let mut folded_concats = rustc_hash::FxHashSet::default();
        let mut folded_operands = rustc_hash::FxHashSet::default();
        let mut signed_integer_literals = rustc_hash::FxHashSet::default();
        for (expr, node) in body.exprs.iter() {
            if self.language.is_kotlin() {
                match node {
                    Expr::StringConcat(_)
                    | Expr::Literal(vlie_hir_queries::Literal {
                        kind: LiteralKind::String(_),
                    }) => {
                        string_parts.insert(expr);
                    }
                    Expr::BinaryOp {
                        lhs,
                        rhs,
                        op: BinaryOp::Add,
                    } if string_parts.contains(lhs) && string_parts.contains(rhs) => {
                        string_parts.insert(expr);
                        folded_concats.insert(expr);
                        folded_operands.extend([*lhs, *rhs]);
                    }
                    _ => {}
                }
                // Raw FIR folds unary signs on unsuffixed integer literals,
                // even through a sequence of nested unary signs.
                match node {
                    Expr::Literal(vlie_hir_queries::Literal {
                        kind: LiteralKind::Int(_),
                    }) => {
                        signed_integer_literals.insert(expr);
                    }
                    Expr::UnaryOp {
                        expr: operand,
                        op: UnaryOp::Plus | UnaryOp::Neg,
                    } if signed_integer_literals.contains(operand) => {
                        signed_integer_literals.insert(expr);
                        synthetic_values.insert(*operand);
                    }
                    _ => {}
                }
                // FIR writes the lvalue through a generated access. Its
                // receiver and index arguments retain their written types.
                match node {
                    Expr::Assign { target, .. }
                        if source
                            .expr_source(*target)
                            .and_then(Option::as_ref)
                            .is_some_and(|ptr| ptr.kind() == SyntaxKind::KT_INDEX_EXPR) =>
                    {
                        synthetic_values.insert(*target);
                    }
                    Expr::CompoundAssign { target, .. }
                        if result.compound_assign_operator(expr)
                            != Some(CompoundAssignOperator::Assign) =>
                    {
                        synthetic_values.insert(*target);
                    }
                    Expr::PreIncrement { target }
                    | Expr::PreDecrement { target }
                    | Expr::PostIncrement { target }
                    | Expr::PostDecrement { target } => {
                        synthetic_values.insert(*target);
                    }
                    _ => {}
                }
            } else {
                match node {
                    // A `new T[]{...}` is one javac expression. Its nested
                    // braces are not a second attributed array expression.
                    Expr::ArrayNew {
                        initializer: Some(id),
                        ..
                    } => {
                        synthetic_values.insert(*id);
                    }
                    Expr::UnaryOp {
                        expr: operand,
                        op: UnaryOp::Neg,
                    } if self.is_decimal_integer(body, source, *operand, base) => {
                        // Javac's parser forms one negative decimal
                        // integer/long literal from the sign and token.
                        synthetic_values.insert(*operand);
                    }
                    _ => {}
                }
            }
        }
        for (expr, ty) in result.expr_types.iter() {
            if signed_integer_literals.contains(&expr) && synthetic_values.contains(&expr) {
                continue;
            }
            let folded_concat = folded_concats.contains(&expr);
            let folded_operand = folded_operands.contains(&expr);
            if folded_concat && folded_operand {
                continue;
            }
            if local_functions.contains(&expr) {
                continue;
            }
            let Some(Some(ptr)) = source.expr_source(expr) else {
                continue;
            };
            let node = &body.exprs[expr];
            // Lowered artificial expressions have no source. Java statement
            // blocks and loop/jump statements are not expressions in javac.
            if self.language == Language::Java
                && matches!(
                    node,
                    Expr::Block { .. }
                        | Expr::Loop { .. }
                        | Expr::If { .. }
                        | Expr::Throw(_)
                        | Expr::Return { .. }
                        | Expr::Break { .. }
                        | Expr::Continue { .. }
                        | Expr::Yield { .. }
                        | Expr::Assert { .. }
                        | Expr::Synchronized { .. }
                        | Expr::Try { .. }
                        | Expr::ForEach { .. }
                )
            {
                // Java's conditional expression is lowered to If too; its
                // source node is an expression rather than an if statement.
                if !matches!(ptr.kind(), vlie_syntax_kind::SyntaxKind::TERNARY_EXPR) {
                    continue;
                }
            }
            // Kotlin lowers a for-loop to compiler-generated iteration and
            // gives its written range to the statement, which has no value.
            if self.language.is_kotlin()
                && matches!(
                    ptr.kind(),
                    SyntaxKind::KT_FOR_STMT
                        | SyntaxKind::KT_WHILE_STMT
                        | SyntaxKind::KT_DO_WHILE_STMT
                        | SyntaxKind::KT_CLASS_DECL
                        | SyntaxKind::KT_OBJECT_DECL
                        | SyntaxKind::KT_CLASS_BODY
                )
            {
                continue;
            }
            // A type or package qualifying a selection has no value type.
            if self.language == Language::Java
                && matches!(
                    node,
                    Expr::Match {
                        is_expression: false,
                        ..
                    }
                )
            {
                continue;
            }
            if matches!(node, Expr::Path(_) | Expr::FieldAccess { .. })
                && (result.named_type(expr).is_some_and(|id| {
                    self.language == Language::Java || !self.is_kotlin_singleton(id)
                }) || result
                    .path_resolutions
                    .get(expr)
                    .is_some_and(|id| matches!(id.kind, DefKind::Package(_))))
            {
                continue;
            }
            let written_range = ptr.file_range(base);
            let range = if self.language.is_kotlin() {
                self.update_operator_range(written_range, node)
                    .unwrap_or(written_range)
            } else {
                written_range
            };
            let suppressed_assignment = self.language.is_kotlin()
                && match node {
                    Expr::Assign { target, .. } => {
                        // An indexed assignment can be a written `set` call;
                        // a plugin assignment operator can itself be a real call.
                        let indexed = source
                            .expr_source(*target)
                            .and_then(Option::as_ref)
                            .is_some_and(|ptr| ptr.kind() == SyntaxKind::KT_INDEX_EXPR);
                        !indexed
                            && result.compound_assign_operator(expr)
                                != Some(CompoundAssignOperator::Assign)
                    }
                    Expr::CompoundAssign { .. } => {
                        result.compound_assign_operator(expr)
                            != Some(CompoundAssignOperator::Assign)
                    }
                    _ => false,
                };
            let suppressed_value = synthetic_values.contains(&expr)
                || suppressed_assignment
                || self.language.is_kotlin() && matches!(node, Expr::Spread(_));
            let signature = self.invocation_signature(result, facts, body, expr, ty);
            // javac represents a rejected method selection with an error
            // type, even when there is no attributed method signature.
            if self.language == Language::Java
                && matches!(ty.kind(db), TypeKind::Error)
                && signature.is_none()
                && result.call_resolutions.get(expr).is_none()
                && result.diagnostics.iter().any(|d| {
                    d.kind.level_rule().resolve(|_| false) == vlie_diagnostics::Severity::Error
                        && source.expr_range_in_body(expr).contains_range(d.range)
                })
                && let Expr::Call { receiver, .. } = node
                && let Some(at) = vlie_hir_queries::body_sites(db, function)
                    .java()
                    .invocation_position_at(&expr, base)
            {
                let before = self
                    .significant_tokens
                    .partition_point(|&(start, _, _)| start < u32::from(at));
                if let Some(&(start, end, _)) = before
                    .checked_sub(1)
                    .and_then(|i| self.significant_tokens.get(i))
                {
                    let selector = TextRange::new(TextSize::from(start), TextSize::from(end));
                    if range.contains_range(selector) {
                        let start = receiver.map_or(selector.start(), |_| range.start());
                        self.push(
                            out,
                            TextRange::new(start, selector.end()),
                            TypeRole::Expression,
                            self.semantic(ty, &[]),
                        );
                    }
                }
            }
            let expression_type = if self.language == Language::Java
                && let Expr::Lambda {
                    body: lambda_body, ..
                } = node
                && matches!(body.exprs[*lambda_body], Expr::Block { .. })
                && matches!(ty.kind(db), TypeKind::Function { .. })
                && let Some(target) = facts.functional_target(expr)
                && matches!(target.kind(db), TypeKind::Applied { args, .. } if args.is_empty())
            {
                target
            } else if self.language.is_kotlin() && body.delegated_class(expr).is_some() {
                // This call initializes the instance under construction.
                // FIR's delegated constructor call has a Unit value;
                // the resolved constructor still retains its own type.
                vlie_type_views::kotlin_view::unit_type(db, self.view)
            } else if self.language.is_kotlin() && matches!(node, Expr::MethodRef { .. }) {
                self.reflective_callable(facts, expr, ty)
            } else if self.language.is_kotlin()
                && matches!(node, Expr::CompoundAssign { .. })
                && result.compound_assign_operator(expr) == Some(CompoundAssignOperator::Assign)
            {
                // This statement invokes the assignment convention;
                // the target's type is the receiver, not its result.
                facts
                    .invocation(expr)
                    .and_then(|call| call.signature_result)
                    .unwrap_or_else(|| vlie_type_views::kotlin_view::unit_type(db, self.view))
            } else {
                ty
            };
            let coerced_body = unit_bodies.contains(&expr);
            if !suppressed_value && (!coerced_body || !matches!(node, Expr::Block { .. })) {
                let observed = if range != written_range {
                    // FIR's real source for a Kotlin update is the operator
                    // call. Use its result where the selected signature
                    // was retained, including a covariant custom `inc`.
                    signature
                        .as_ref()
                        .and_then(|signature| match &signature.shape {
                            SemanticShape::Function { result, .. } => Some((**result).clone()),
                            _ => None,
                        })
                        .unwrap_or_else(|| self.semantic(expression_type, &[]))
                } else {
                    self.semantic(expression_type, &[])
                };
                self.push(out, range, TypeRole::Expression, observed.clone());
                if self.language == Language::Java {
                    for wrapper in
                        self.java_parentheses(range, source.parenthesized_range_at(&expr, base))
                    {
                        self.push(out, wrapper, TypeRole::Expression, observed.clone());
                    }
                }
            }
            if coerced_body {
                // A Unit-target lambda has the raw value of its last
                // expression and a converted Unit block result. FIR gives
                // the two the same source range for a one-expression body.
                let unit = vlie_type_views::kotlin_view::unit_type(db, self.view);
                self.push(out, range, TypeRole::Expression, self.semantic(unit, &[]));
            }
            let solved = result
                .method_type_args(expr)
                .or_else(|| facts.method_type_args(expr));
            // javac records a creation's class type arguments before its own
            // constructor type arguments. For Kotlin calls the solved call
            // arguments are already in the compiler's declaration order.
            let mut types = Vec::new();
            let mut class_owner = None;
            if self.language == Language::Java
                && matches!(node, Expr::New { .. } | Expr::NewAnonymous { .. })
                && let TypeKind::Applied { base, args, .. } = ty.kind(db)
            {
                class_owner = Some(*base);
                types.extend(
                    args.iter()
                        .filter_map(TypeArg::inner)
                        .map(|t| self.semantic(t, &[])),
                );
            }
            if let Some(solved) = solved
                && class_owner != Some(solved.owner)
            {
                types.extend(solved.args.iter().map(|&t| self.semantic(t, &[])));
            }
            if !types.is_empty() && !suppressed_assignment && !folded_concat {
                self.push(
                    out,
                    range,
                    TypeRole::TypeArguments,
                    SemanticType::new(SemanticShape::Tuple { types }, TypeNullability::Unknown),
                );
            }
            let function_block = self.language.is_kotlin()
                && body.body_expr == Some(expr)
                && matches!(node, Expr::Block { .. });
            let expected_range = if self.language.is_kotlin()
                && let Expr::Spread(inner) = node
            {
                // FIR represents the spread's actual operand as real source;
                // the HIR spread node is a wrapper around it.
                source.expr_range_at(*inner, base)
            } else if self.language == Language::Java {
                let explicit = source.parenthesized_range_at(&expr, base);
                self.java_parentheses(range, explicit)
                    .last()
                    .copied()
                    .or(explicit)
                    .unwrap_or(range)
            } else {
                range
            };
            if !function_block
                && let Some(expected) = facts
                    .assignment_target(expr)
                    .or_else(|| facts.functional_target(expr))
                && !anonymous_sam_targets.contains(&(expr, expected))
            {
                self.push(
                    out,
                    expected_range,
                    TypeRole::Expected,
                    self.semantic(expected, &[]),
                );
            }
            let start = facts
                .argument_targets
                .partition_point(|(id, _)| id.into_raw().into_u32() < expr.into_raw().into_u32());
            for (_, expected) in facts.argument_targets[start..]
                .iter()
                .take_while(|(id, _)| *id == expr)
            {
                if folded_operand || anonymous_sam_targets.contains(&(expr, *expected)) {
                    continue;
                }
                self.push(
                    out,
                    expected_range,
                    TypeRole::Expected,
                    self.semantic(*expected, &[]),
                );
            }
            if !suppressed_assignment
                && !folded_concat
                && let Some(signature) = signature
            {
                self.push(out, range, TypeRole::Signature, signature);
            }
            if self.language == Language::Java
                && let Expr::Lambda {
                    params,
                    body: lambda_body,
                    ..
                } = node
                && let Some(return_type) = facts.lambda_target(expr).or_else(|| {
                    let descriptor = facts.intrinsic_signatures.get(expr)?;
                    match descriptor.kind(db) {
                        TypeKind::Function { ret, .. } => Some(*ret),
                        _ => None,
                    }
                })
            {
                // A contextual recovery descriptor has already been emitted
                // above. Binding types describe successfully attributed inputs.
                if facts.intrinsic_signatures.get(expr).is_none()
                    && let Some(parameters) = params
                        .iter()
                        .map(|&pat| match body.pats[pat] {
                            Pat::Bind { binding, .. } => result
                                .binding_types
                                .get(binding)
                                .map(|&ty| self.semantic(ty, &[])),
                            _ => None,
                        })
                        .collect::<Option<Vec<_>>>()
                {
                    let signature = SemanticType::new(
                        SemanticShape::Function {
                            parameters,
                            result: Box::new(self.semantic(return_type, &[])),
                            receiver: None,
                            suspend: false,
                        },
                        TypeNullability::Unknown,
                    );
                    self.push(out, range, TypeRole::Signature, signature);
                }
                if !matches!(body.exprs[*lambda_body], Expr::Block { .. }) {
                    let range = source.expr_range_at(*lambda_body, base);
                    self.push(
                        out,
                        range,
                        TypeRole::Expected,
                        self.semantic(return_type, &[]),
                    );
                }
            }
        }
        let mut untyped = Vec::new();
        for (_, stmt) in body.stmts.iter() {
            if let Stmt::Let {
                pat,
                type_ref,
                initializer,
                ..
            } = stmt
                && type_ref.as_ref().is_none_or(|ty| ty.is_var())
            {
                if let Some(lambda) = initializer.filter(|lambda| local_functions.contains(lambda))
                    && let Pat::Bind { binding, .. } = body.pats[*pat]
                    && let Expr::Lambda { return_type, .. } = &body.exprs[lambda]
                {
                    if return_type.is_none()
                        && let Some(range) = source.binding_name_range_at(binding, base)
                        && let Some(ty) = result.expr_types.get(lambda)
                        && let TypeKind::Function { ret, .. } = ty.kind(db)
                    {
                        self.push(out, range, TypeRole::Declaration, self.semantic(*ret, &[]));
                    }
                } else {
                    collect_bindings(body, *pat, &mut untyped);
                }
            }
        }
        for (_, expr) in body.exprs.iter() {
            if let Expr::Lambda {
                params,
                param_types,
                ..
            } = expr
            {
                for (n, &pat) in params.iter().enumerate() {
                    if param_types
                        .get(n)
                        .and_then(Option::as_ref)
                        .is_none_or(|ty| ty.is_var())
                    {
                        collect_bindings(body, pat, &mut untyped);
                    }
                }
            }
        }
        for binding in untyped {
            if let Some(range) = source.binding_name_range_at(binding, base)
                && let Some(&ty) = result.binding_types.get(binding)
            {
                self.push(out, range, TypeRole::Declaration, self.semantic(ty, &[]));
            }
        }
        if self.language.is_kotlin() {
            self.property(out, function);
            for value in vlie_hir_queries::class_init_property_values(db, function) {
                self.property(out, value);
            }
            if let Some(item) =
                function.declaration(db, vlie_item_tree::queries::item_tree(db, self.source))
                && item.return_type.is_none()
                && let Some(ty) = if item.has_expression_body {
                    vlie_inference_interface::body_inference_hooks::fn_inferred_return_type(
                        db, function,
                    )
                } else {
                    Some(vlie_type_views::kotlin_view::unit_type(db, self.view))
                }
            {
                let name = if function.inner_class(db).is_some() {
                    vlie_hir_queries::body_syntax(db, function).and_then(|green| {
                        vlie_parse_queries::SyntaxNode::new_root(green)
                            .children()
                            .find(|child| child.kind() == vlie_syntax_kind::SyntaxKind::KT_NAME)
                            .map(|name| name.text_range() + base)
                    })
                } else {
                    vlie_hir_queries::decl_name_ranges(db, self.source)
                        .get(item.ast_id.0 as usize)
                        .copied()
                };
                if let Some(range) = name {
                    self.push(out, range, TypeRole::Declaration, self.semantic(ty, &[]));
                }
            }
        }
    }

    fn property(&self, out: &mut Vec<TypeRecord>, function: FunctionLoc<'db>) {
        let db = self.db;
        let body = vlie_hir_queries::function_body(db, function);
        let base = vlie_hir_queries::body_base_offset(db, function);
        if let Some(range) = body.source_map.implicit_property_name_at(base)
            && let Some(ty) =
                vlie_inference_interface::body_inference_hooks::property_type_from_body(
                    db, function,
                )
        {
            self.push(out, range, TypeRole::Declaration, self.semantic(ty, &[]));
        }
    }

    fn is_kotlin_singleton(&self, id: vlie_salsa::TypeId<'db>) -> bool {
        id.is(self.db, vlie_salsa::WellKnownType::KotlinUnit)
            || matches!(
                vlie_declaration_index::type_decl_in(self.db, self.view, id).kind(self.db),
                vlie_declaration_types::DeclKind::Object
                    | vlie_declaration_types::DeclKind::CompanionObject
            )
    }

    /// The natural type of an unadapted callable reference before conversion
    /// to its contextual function target. Both types remain observable.
    fn reflective_callable(
        &self,
        facts: &vlie_inference_context::state::BodyLoweringFacts<'db>,
        expr: ExprId<'db>,
        ty: Type<'db>,
    ) -> Type<'db> {
        let Some(site) = facts.reference_site(expr) else {
            return ty;
        };
        let TypeKind::Function {
            receiver,
            params,
            ret,
            ..
        } = ty.kind(self.db)
        else {
            return ty;
        };
        if site.kotlin_adapted {
            return ty;
        }
        if let Some(mutable) = site.kotlin_property_mutable {
            let mut all = receiver.iter().chain(params.iter()).copied();
            let recv = all.next();
            if all.next().is_none() {
                return vlie_type_views::function_class::reflected_property_class(
                    self.db, self.view, recv, *ret, mutable,
                )
                .unwrap_or(ty);
            }
            return ty;
        }
        vlie_type_views::function_class::reflected_function_class(self.db, self.view, ty)
            .unwrap_or(ty)
    }

    fn token_span(&self, range: TextRange) -> Option<(usize, usize)> {
        let start = u32::from(range.start());
        let end = u32::from(range.end());
        let first = self
            .significant_tokens
            .partition_point(|&(_, token_end, _)| token_end <= start);
        let last = self
            .significant_tokens
            .partition_point(|&(token_start, _, _)| token_start < end);
        (first < last).then_some((first, last))
    }

    fn update_operator_range(&self, range: TextRange, node: &Expr<'db>) -> Option<TextRange> {
        let (first, last) = self.token_span(range)?;
        let (index, kind) = match node {
            Expr::PreIncrement { .. } => (first, SyntaxKind::PLUS_PLUS),
            Expr::PreDecrement { .. } => (first, SyntaxKind::MINUS_MINUS),
            Expr::PostIncrement { .. } => (last - 1, SyntaxKind::PLUS_PLUS),
            Expr::PostDecrement { .. } => (last - 1, SyntaxKind::MINUS_MINUS),
            _ => return None,
        };
        let (start, end, actual) = self.significant_tokens[index];
        (actual == kind).then_some(TextRange::new(TextSize::from(start), TextSize::from(end)))
    }

    fn is_decimal_integer(
        &self,
        body: &Body<'db>,
        source: &vlie_hir_queries::BodySourceMap<'db>,
        id: ExprId<'db>,
        base: TextSize,
    ) -> bool {
        if !matches!(&body.exprs[id], Expr::Literal(literal) if matches!(literal.kind, LiteralKind::Int(_) | LiteralKind::Long(_)))
            || source.parenthesized_range_at(&id, base).is_some()
        {
            return false;
        }
        let Some((first, last)) = self.token_span(source.expr_range_at(id, base)) else {
            return false;
        };
        if last != first + 1 {
            return false;
        }
        let (start, end, _) = self.significant_tokens[first];
        // A leading zero makes an integer token octal (or hex/binary with
        // its introducer). Javac folds `-` only for radix-ten int/long tokens.
        self.text
            .get(start as usize..end as usize)
            .is_some_and(|text| {
                text.as_bytes()
                    .first()
                    .is_some_and(|ch| matches!(ch, b'1'..=b'9'))
            })
    }

    /// Javac attributes the explicit JCParens wrappers around a value, and
    /// the required parentheses of control conditions and switch selectors.
    /// The HIR represents the same value by the expression inside them.
    fn java_parentheses(&self, range: TextRange, explicit: Option<TextRange>) -> Vec<TextRange> {
        let Some((mut first, mut last)) = self.token_span(range) else {
            return Vec::new();
        };
        let mut wrappers = Vec::new();
        let tokens = &self.significant_tokens;
        let bounds = explicit.and_then(|outer| self.token_span(outer));
        while let Some((outer_first, outer_last)) = bounds {
            if first <= outer_first
                || last >= outer_last
                || tokens[first - 1].2 != SyntaxKind::L_PAREN
                || tokens[last].2 != SyntaxKind::R_PAREN
            {
                break;
            }
            first -= 1;
            last += 1;
            wrappers.push(TextRange::new(
                TextSize::from(tokens[first].0),
                TextSize::from(tokens[last - 1].1),
            ));
        }
        if first >= 2
            && last < tokens.len()
            && tokens[first - 1].2 == SyntaxKind::L_PAREN
            && tokens[last].2 == SyntaxKind::R_PAREN
            && matches!(
                tokens[first - 2].2,
                SyntaxKind::IF_KW
                    | SyntaxKind::WHILE_KW
                    | SyntaxKind::SWITCH_KW
                    | SyntaxKind::SYNCHRONIZED_KW
            )
        {
            wrappers.push(TextRange::new(
                TextSize::from(tokens[first - 1].0),
                TextSize::from(tokens[last].1),
            ));
        }
        wrappers
    }

    fn push(&self, out: &mut Vec<TypeRecord>, range: TextRange, role: TypeRole, ty: SemanticType) {
        let start = u32::from(range.start());
        let end = u32::from(range.end());
        // Green source nodes own leading/trailing trivia unlike compiler
        // AST nodes. Use lexed token boundaries so comments inside strings
        // or template literals never change the significant range.
        let Some((first, last)) = self.token_span(range) else {
            return;
        };
        let start = start.max(self.significant_tokens[first].0) as usize;
        let end = end.min(self.significant_tokens[last - 1].1) as usize;
        if let (Some(start), Some(end)) = (
            self.coordinates.byte_position(start),
            self.coordinates.byte_position(end),
        ) {
            out.push(TypeRecord {
                range: TypeSourceRange {
                    file: self.file.clone(),
                    start,
                    end,
                },
                role,
                ty: ty.normalize(),
            });
        }
    }

    fn semantic(&self, ty: Type<'db>, captures: &[Type<'db>]) -> SemanticType {
        self.semantic_bounded(ty, captures, 0)
    }

    fn semantic_bounded(
        &self,
        ty: Type<'db>,
        captures: &[Type<'db>],
        depth: usize,
    ) -> SemanticType {
        /// Maximum type-tree depth translated into a [`SemanticType`].
        const MAX_SEMANTIC_TYPE_DEPTH: usize = 512;
        if depth >= MAX_SEMANTIC_TYPE_DEPTH {
            return SemanticType::new(SemanticShape::Error, TypeNullability::Unknown);
        }
        let db = self.db;
        let kotlin = self.language.is_kotlin();
        let nullability = match ty.nullability(db) {
            Nullability::NotNull => TypeNullability::NotNull,
            Nullability::Nullable => TypeNullability::Nullable,
            Nullability::Unknown => TypeNullability::Unknown,
        };
        let next_depth = depth + 1;
        let nominal = |name| SemanticShape::Nominal {
            name,
            arguments: Vec::new(),
            outer: None,
        };
        let shape = match ty.kind(db) {
            TypeKind::Error | TypeKind::InferVar { .. } => SemanticShape::Error,
            TypeKind::Never => SemanticShape::Bottom,
            TypeKind::Unit if kotlin => nominal("kotlin.Unit".into()),
            TypeKind::Unit => SemanticShape::Void,
            TypeKind::Primitive(p) if kotlin => nominal(format!("kotlin.{}", p.kotlin_name())),
            TypeKind::Primitive(p) => SemanticShape::Primitive {
                name: p.kotlin_name().to_ascii_lowercase(),
            },
            TypeKind::IntegerLiteral(c) if c.unsigned => nominal("kotlin.UInt".into()),
            TypeKind::IntegerLiteral(_) => nominal("kotlin.Int".into()),
            TypeKind::Applied { base, .. }
                if matches!(base.origin(db), DeclOrigin::Anonymous { .. }) =>
            {
                let direct =
                    vlie_type_hierarchy::supertypes::direct_supertypes(db, self.view, *base);
                let types = vlie_type_hierarchy::supertypes::parameterized_supertypes(db, self.view, ty)
                    .iter()
                    .copied()
                    .filter(|super_ty| {
                        matches!(super_ty.kind(db), TypeKind::Applied { base, .. } if direct.contains(base))
                    })
                    .map(|t| self.semantic_bounded(t, captures, next_depth))
                    .collect();
                SemanticShape::Anonymous { types }
            }
            TypeKind::Applied { base, args, outer } => {
                let name = base.fqn(db).display();
                let name = if kotlin && matches!(base.origin(db), DeclOrigin::Local { .. }) {
                    // A local class's FqName contains its local class path,
                    // with no package. K2 qualifies that path with <local>.
                    format!("<local>.{name}")
                } else if kotlin {
                    vlie_metadata_kotlin::kotlin_mapped_name(&name)
                        .unwrap_or(&name)
                        .to_string()
                } else {
                    name
                };
                let arguments = args
                    .iter()
                    .map(|arg| {
                        let variance = match arg {
                            TypeArg::Invariant(_) => TypeVariance::Invariant,
                            TypeArg::Covariant(_) => TypeVariance::Out,
                            TypeArg::Contravariant(_) => TypeVariance::In,
                            TypeArg::Star => TypeVariance::Star,
                        };
                        SemanticArgument {
                            variance,
                            ty: arg
                                .inner()
                                .map(|t| self.semantic_bounded(t, captures, next_depth)),
                        }
                    })
                    .collect();
                let outer =
                    outer.map(|ty| Box::new(self.semantic_bounded(ty, captures, next_depth)));
                SemanticShape::Nominal {
                    name,
                    arguments,
                    outer,
                }
            }
            TypeKind::Array(element) if kotlin => match element.kind(db) {
                TypeKind::Primitive(primitive) => {
                    nominal(primitive.kotlin_array_class_name().into())
                }
                _ => SemanticShape::Nominal {
                    name: "kotlin.Array".into(),
                    arguments: vec![SemanticArgument {
                        variance: TypeVariance::Invariant,
                        ty: Some(self.semantic_bounded(*element, captures, next_depth)),
                    }],
                    outer: None,
                },
            },
            TypeKind::Array(element) => SemanticShape::Array {
                element: Box::new(self.semantic_bounded(*element, captures, next_depth)),
            },
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend,
            } => {
                let parameters = params
                    .iter()
                    .copied()
                    .map(|t| self.semantic_bounded(t, captures, next_depth))
                    .collect();
                let result = Box::new(self.semantic_bounded(*ret, captures, next_depth));
                let receiver =
                    receiver.map(|ty| Box::new(self.semantic_bounded(ty, captures, next_depth)));
                SemanticShape::Function {
                    parameters,
                    result,
                    receiver,
                    suspend: *suspend,
                }
            }
            TypeKind::TypeParam { owner, index } => {
                let name = vlie_hir_queries::class_type_params(db, self.view, *owner)
                    .get(usize::from(*index))
                    .map_or_else(|| format!("T{index}"), |param| param.name.to_string());
                SemanticShape::TypeParameter { name }
            }
            TypeKind::Intersection(parts) => SemanticShape::Intersection {
                types: parts
                    .iter()
                    .copied()
                    .map(|t| self.semantic_bounded(t, captures, next_depth))
                    .collect(),
            },
            TypeKind::Flexible { lower, upper } => {
                let lower = Box::new(self.semantic_bounded(*lower, captures, next_depth));
                let upper = Box::new(self.semantic_bounded(*upper, captures, next_depth));
                SemanticShape::Flexible { lower, upper }
            }
            TypeKind::Captured { .. } if captures.contains(&ty) => SemanticShape::CaptureRef,
            TypeKind::Captured { upper, lower, .. } => {
                let mut within = captures.to_vec();
                within.push(ty);
                let lower =
                    lower.filter(|value| kotlin || !matches!(value.kind(db), TypeKind::Never));
                let lower =
                    lower.map(|value| Box::new(self.semantic_bounded(value, &within, next_depth)));
                let upper = Box::new(self.semantic_bounded(
                    ty.captured_upper(db).unwrap_or(*upper),
                    &within,
                    next_depth,
                ));
                SemanticShape::Captured { lower, upper }
            }
        };
        let nullability = if !kotlin
            && matches!(shape, SemanticShape::Bottom)
            && nullability == TypeNullability::Unknown
        {
            // Java's null literal uses Never with Unknown internally so it
            // converts to any reference type. Its compiler-independent
            // value type is nullable bottom, as javac's NULL mirror states.
            TypeNullability::Nullable
        } else if (matches!(shape, SemanticShape::TypeParameter { .. })
            && nullability != TypeNullability::Nullable)
            || (!kotlin
                && !matches!(
                    shape,
                    SemanticShape::Bottom
                        | SemanticShape::Primitive { .. }
                        | SemanticShape::Void
                        | SemanticShape::Error
                ))
        {
            TypeNullability::Unknown
        } else {
            nullability
        };
        // Vlie's three-state nullability represents an unannotated Java
        // reference in a Kotlin view by Unknown. FIR represents that same
        // platform type by a flexible non-null/nullable pair. Preserve the
        // nominal constructor and every nested projection in each bound.
        // Flexible types with different constructors retain their full
        // explicit bounds above.
        if kotlin
            && nullability == TypeNullability::Unknown
            && matches!(ty.kind(db), TypeKind::Applied { .. } | TypeKind::Array(_))
            && matches!(shape, SemanticShape::Nominal { .. })
        {
            return SemanticType::new(
                SemanticShape::Flexible {
                    lower: Box::new(SemanticType::new(shape.clone(), TypeNullability::NotNull)),
                    upper: Box::new(SemanticType::new(shape, TypeNullability::Nullable)),
                },
                TypeNullability::Unknown,
            );
        }
        SemanticType::new(shape, nullability)
    }

    fn invocation_signature(
        &self,
        result: &vlie_hir_queries::InferenceResult<'db>,
        facts: &vlie_inference_context::state::BodyLoweringFacts<'db>,
        body: &Body<'db>,
        expr: ExprId<'db>,
        ret: Type<'db>,
    ) -> Option<SemanticType> {
        if let Some(&ty) = facts.intrinsic_signatures.get(expr) {
            return Some(self.semantic(ty, &[]));
        }
        let invocation = facts.invocation(expr)?;
        let (DefKind::Function(member) | DefKind::Constructor(member)) = invocation.member.kind
        else {
            return None;
        };
        let return_type = if self.language == Language::Java
            && matches!(invocation.member.kind, DefKind::Constructor(_))
        {
            SemanticType::new(SemanticShape::Void, TypeNullability::NotNull)
        } else {
            self.semantic(invocation.signature_result.unwrap_or(ret), &[])
        };
        let extension = invocation
            .extension_receiver
            .map(|ty| Box::new(self.semantic(ty, &[])));
        if let Some(params) = &invocation.signature_parameters {
            return Some(SemanticType::new(
                SemanticShape::Function {
                    parameters: params.iter().map(|&ty| self.semantic(ty, &[])).collect(),
                    result: Box::new(return_type),
                    receiver: extension,
                    suspend: invocation.suspend,
                },
                TypeNullability::Unknown,
            ));
        }
        let db = self.db;
        let params = vlie_type_relations::member_parameters::member_parameters_in_view(
            db,
            self.view,
            member.owner,
            member.owner,
            member.index,
        )?;
        let receiver = result
            .dispatch_receiver_type(expr)
            .or_else(|| match body.exprs[expr] {
                Expr::Call {
                    receiver: Some(id), ..
                } => result.expr_types.get(id),
                Expr::New { .. } | Expr::NewAnonymous { .. } => Some(ret),
                _ => None,
            });
        let owner_receiver = receiver.and_then(|receiver| {
            if matches!(receiver.kind(db), TypeKind::Applied { base, .. } if *base == member.owner)
            {
                Some(receiver)
            } else {
                vlie_type_hierarchy::supertypes::parameterized_supertypes(db, self.view, receiver).iter().copied().find(|ty| {
                    matches!(ty.kind(db), TypeKind::Applied { base, .. } if *base == member.owner)
                })
            }
        });
        let mut parameters = Vec::new();
        for &param in &params.types {
            let mut ty = param;
            if let Some(receiver) = owner_receiver
                && let TypeKind::Applied { args, .. } = receiver.kind(db)
            {
                let arguments =
                    vlie_inference_context::context::type_args_as_types(db, member.owner, args);
                ty = vlie_inference_context::context::substitute_owner_type_params(
                    db,
                    member.owner,
                    ty,
                    &arguments,
                    None,
                );
            }
            if let Some(solved) = result
                .method_type_args(expr)
                .or_else(|| facts.method_type_args(expr))
            {
                ty = vlie_inference_context::context::substitute_owner_type_params(
                    db,
                    solved.owner,
                    ty,
                    &solved.args,
                    None,
                );
            }
            parameters.push(self.semantic(ty, &[]));
        }
        Some(SemanticType::new(
            SemanticShape::Function {
                parameters,
                result: Box::new(return_type),
                receiver: extension,
                suspend: invocation.suspend,
            },
            TypeNullability::Unknown,
        ))
    }
}

fn collect_bindings<'db>(body: &Body<'db>, pat: PatId<'db>, out: &mut Vec<BindingId<'db>>) {
    let mut pending = vec![pat];
    while let Some(pat) = pending.pop() {
        match &body.pats[pat] {
            Pat::Bind { binding, subpat } => {
                out.push(*binding);
                if let Some(sub) = subpat {
                    pending.push(*sub);
                }
            }
            Pat::Destructure { fields, .. } => {
                pending.extend(fields.iter().rev().copied());
            }
            _ => {}
        }
    }
}
