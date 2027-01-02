// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether Kotlin accepts the default value of an added parameter.
//!
//! The value is inferred where it will stand: as the initializer of a
//! variable of the parameter's type, in a body of the changed function that
//! binds the parameters before it. A default value and an initializer meet
//! their declared type by the same rules. The rules that hold for a default
//! value alone are checked here on what inference resolved.

use smol_str::{SmolStr, format_smolstr};
use vlie_core::Language;
use vlie_declaration_types::InlineParamKind;
use vlie_diagnostics::Severity;
use vlie_hir_queries::flow::FlowSkeleton;
use vlie_hir_queries::{
    DefKind, DetachedBody, Expr, ExprId, FunctionLoc, InferenceResult, MemberId, Pat, PatId,
};
use vlie_inference_bodies::InlineCallee;
use vlie_item_tree::{Modifiers, Visibility};
use vlie_parse_queries::ast::kotlin::labels::{ReturnTarget, return_target, used_label};
use vlie_parse_queries::{ParseMode, SyntaxNode};
use vlie_salsa::TypeId;
use vlie_syntax_kind::{SyntaxKind, SyntaxKind::*};
use vlie_type_model::{Nullability, Type, TypeKind};

use super::declaration::may_read;
use super::effects::tokens;
use super::{Declaration, Refusal};
use crate::navigation::type_decl;

/// The syntax kinds of a type that a Kotlin parameter can write.
pub const WRITTEN_TYPES: [SyntaxKind; 5] = [
    KT_USER_TYPE,
    KT_NULLABLE_TYPE,
    KT_FUNCTION_TYPE,
    KT_PAREN_TYPE,
    KT_DEFINITELY_NON_NULL_TYPE,
];

/// An added parameter that isn't part of the function yet.
pub struct Added<'a> {
    pub index: usize,
    pub name: &'a str,
    pub written: &'a SyntaxNode,
    pub value: &'a SyntaxNode,
    pub modifiers: Modifiers,
}

/// Check that the default value of `added` is one of its type, in the scope
/// of `declaration` and at the parameter's place.
///
/// # Errors
///
/// Kotlin rejects the value, or its type can't be inferred.
pub fn check(
    declaration: &Declaration<'_>,
    func: FunctionLoc<'_>,
    added: &Added<'_>,
) -> Result<(), Refusal> {
    let value = Value::infer(declaration, func, added)?;
    value.is_well_typed(added)?;
    value.jumps_stay_inside()?;
    value.suspends_only_in_lambdas()?;
    if declaration.item.modifiers.is_inline() {
        value.is_inlined_everywhere(added)?;
        value.reads_inline_parameters_in_place(added)?;
    }
    Ok(())
}

fn invalid(reason: impl Into<SmolStr>) -> Refusal {
    Refusal::InvalidDefault(reason.into())
}

/// A default value in the body that stands in for its declaration.
struct Value<'a, 'db> {
    declaration: &'a Declaration<'db>,
    detached: DetachedBody<'db>,
    types: InferenceResult<'db>,
    /// The variable that takes the value, in the tree of the body.
    variable: SyntaxNode,
    /// The value there, without parentheses.
    node: SyntaxNode,
    expr: ExprId<'db>,
}

impl<'a, 'db> Value<'a, 'db> {
    fn infer(
        declaration: &'a Declaration<'db>,
        func: FunctionLoc<'db>,
        added: &Added<'_>,
    ) -> Result<Self, Refusal> {
        let mut text = String::from("fun added(");
        for parameter in &declaration.parameters[..added.index] {
            // A comment on the line above a parameter ends there.
            text.push('\n');
            text.push_str(&without_default(parameter));
            text.push(',');
        }
        // The value keeps its line breaks inside the parentheses, where they
        // end no expression, as they end none in a parameter list.
        text.push_str(&format!(
            ") {{\nval {}: {} = (\n{}\n)\n}}",
            crate::rename::kotlin_name(added.name),
            added.written.text(),
            added.value.text()
        ));
        let parse =
            vlie_parse_queries::parse_text("added.kt", &text, Language::Kotlin, ParseMode::Full);
        let root = parse.cst();
        let function = root.children().find(|node| node.kind() == KT_FUN_DECL);
        let variable = function.as_ref().and_then(|function| {
            function
                .descendants()
                .find(|node| node.kind() == KT_PROPERTY_DECL)
        });
        let (Some(function), Some(variable), true) = (function, variable, parse.errors.is_empty())
        else {
            return Err(Refusal::SyntaxError);
        };
        let detached =
            vlie_hir_queries::lower_detached_kotlin_function(declaration.db, func, &function);
        let mut node = variable.last_child().ok_or(Refusal::SyntaxError)?;
        while node.kind() == KT_PAREN_EXPR {
            node = node.first_child().ok_or(Refusal::SyntaxError)?;
        }
        let types = vlie_inference_bodies::detached_kotlin_inference(
            declaration.db,
            func,
            &detached,
        )
        .ok_or_else(|| {
            invalid(
                "it declares a class or a `var`, which only a declared value can be checked \
                     with; call a function that does",
            )
        })?;
        let expr = detached
            .body
            .source_map
            .expr_for_node(&node, rowan::TextSize::default())
            .ok_or_else(unknown)?;
        Ok(Self {
            declaration,
            detached,
            types,
            variable,
            node,
            expr,
        })
    }

    /// Whether every part of the value has a type, and the whole one that
    /// the parameter takes.
    fn is_well_typed(&self, added: &Added<'_>) -> Result<(), Refusal> {
        let within = self.variable.text_range();
        if let Some(error) = self.types.diagnostics.iter().find(|diagnostic| {
            diagnostic.kind.default_severity() == Severity::Error
                && within.contains_range(diagnostic.range)
        }) {
            return Err(invalid(error.message()));
        }
        let db = self.declaration.db;
        let owner = self.declaration.member.owner;
        if type_decl(db, self.declaration.view, owner).is_kotlin_file_facade(db)
            && self
                .detached
                .body
                .body
                .exprs
                .iter()
                .any(|(_, expr)| matches!(expr, Expr::Super { .. }))
        {
            return Err(invalid("no class is around the function for `super`"));
        }
        let has_type = |expr| {
            self.types
                .expr_types
                .get(expr)
                .is_some_and(|ty: Type<'_>| !ty.has_error(db))
        };
        let parts_known = self
            .types
            .expr_types
            .iter()
            .all(|(_, ty): (ExprId<'_>, Type<'_>)| !ty.has_error(db));
        if !has_type(self.expr) || !parts_known {
            return Err(unknown());
        }
        // Inference reports no mismatch where a type variable is one of the
        // types. In the declaration each stands for one unknown type.
        let given = self.types.expr_types.get(self.expr);
        if let (Some(given), Some(wanted)) = (given, added.written_type(self))
            && (given.has_type_param(db) || wanted.has_type_param(db))
            && !vlie_inference_bodies::is_subtype_in_scope(db, self.declaration.view, given, wanted)
        {
            return Err(invalid("its type isn't that of the parameter"));
        }
        Ok(())
    }

    /// Whether every `return`, `break` and `continue` has its target in the
    /// value: a default value isn't evaluated inside the function.
    fn jumps_stay_inside(&self) -> Result<(), Refusal> {
        let body = &self.detached.body;
        let skeleton = FlowSkeleton::of_body(body, true);
        let targets = skeleton.jump_targets();
        for (id, expr) in body.body.exprs.iter() {
            let inside = match expr {
                Expr::Break { .. } | Expr::Continue { .. } => targets.owner(id).is_some(),
                Expr::Return { .. } => self
                    .node_of(id)
                    .is_some_and(|node| self.returns_inside(&node)),
                _ => true,
            };
            if !inside {
                return Err(invalid("it returns or jumps out of the value"));
            }
        }
        Ok(())
    }

    /// Whether the `return` at `node` leaves a function or lambda of the
    /// value.
    fn returns_inside(&self, node: &SyntaxNode) -> bool {
        let Some(label) = node.children().find(|child| child.kind() == KT_LABEL) else {
            return self
                .around(node)
                .any(|outer| matches!(outer.kind(), KT_ANONYMOUS_FUN_EXPR | KT_FUN_DECL));
        };
        used_label(&label).is_some_and(|label| match return_target(node, &label) {
            ReturnTarget::Function(left) => {
                self.node.text_range().contains_range(left.text_range())
            }
            _ => false,
        })
    }

    /// Whether each call of a suspending function stands in a suspending
    /// lambda. A default value isn't evaluated in the coroutine of the call,
    /// not even that of a suspending function.
    fn suspends_only_in_lambdas(&self) -> Result<(), Refusal> {
        for (call, target) in self.types.call_resolutions.iter() {
            let DefKind::Function(member) = target.kind else {
                continue;
            };
            if self.suspends(member)
                && !self.node_of(call).is_some_and(|node| {
                    self.around(&node)
                        .filter_map(|outer| self.type_of(&outer))
                        .any(|ty| is_suspending(self.declaration.db, ty))
                })
            {
                return Err(invalid("it calls a suspending function"));
            }
        }
        let db = self.declaration.db;
        let body = &self.detached.body.body;
        let scopes = &self.detached.body.scopes;
        for (call_id, expr) in body.exprs.iter() {
            let Expr::Call {
                receiver,
                method_name,
                ..
            } = expr
            else {
                continue;
            };
            let invokes_suspend = match receiver {
                Some(recv) => self
                    .types
                    .expr_types
                    .get(*recv)
                    .is_some_and(|ty| is_suspending(db, ty)),
                None => {
                    let resolved_binding = match self.types.call_resolutions.get(call_id) {
                        Some(target) => match target.kind {
                            DefKind::Local { binding, .. } => Some(binding),
                            _ => None,
                        },
                        None => scopes
                            .bindings_named(scopes.scope_of(call_id), method_name)
                            .next()
                            .map(|(_, binding)| binding),
                    };
                    resolved_binding.is_some_and(|binding| {
                        self.types
                            .binding_types
                            .get(binding)
                            .is_some_and(|ty| is_suspending(db, *ty))
                    })
                }
            };
            if invokes_suspend
                && !self.node_of(call_id).is_some_and(|node| {
                    self.around(&node)
                        .filter_map(|outer| self.type_of(&outer))
                        .any(|ty| is_suspending(db, ty))
                })
            {
                return Err(invalid("it calls a suspending function"));
            }
        }
        Ok(())
    }

    fn suspends(&self, member: MemberId<'db>) -> bool {
        let db = self.declaration.db;
        is_suspend_class(db, member.owner)
            || type_decl(db, self.declaration.view, member.owner)
                .member(db, member.index)
                .is_some_and(|found| found.modifiers.contains(Modifiers::SUSPEND))
    }

    /// Whether the callers of a public inline function can reach all that
    /// the value names, because the compiler copies the value to them.
    fn is_inlined_everywhere(&self, added: &Added<'_>) -> Result<(), Refusal> {
        let ty = added.written_type(self);
        if ty.is_some_and(|ty| {
            let db = self.declaration.db;
            ty.nullability(db) == Nullability::Nullable
                && self.takes_inline(
                    added.modifiers,
                    Some(Type::new(db, ty.kind(db).clone(), Nullability::NotNull)),
                )
        }) {
            return Err(invalid(
                "an inline parameter can't be nullable; add `noinline` to it",
            ));
        }
        if self.takes_inline(added.modifiers, ty)
            && !matches!(
                self.node.kind(),
                KT_LAMBDA_EXPR | KT_ANONYMOUS_FUN_EXPR | KT_CALLABLE_REF
            )
        {
            return Err(invalid(
                "an inline parameter takes a lambda, an anonymous function or a callable reference",
            ));
        }
        let declaration = self.declaration;
        if !self.is_public_api(declaration.member) {
            return Ok(());
        }
        let resolved = self
            .types
            .call_resolutions
            .iter()
            .chain(self.types.path_resolutions.iter())
            .chain(self.types.field_resolutions.iter())
            .map(|(_, target)| target.kind);
        let created = self
            .detached
            .body
            .body
            .exprs
            .iter()
            .filter_map(|(id, _)| Some(self.types.constructor_resolution(id)?.kind));
        for target in resolved.chain(created) {
            let hidden = match target {
                DefKind::Function(member)
                | DefKind::Field(member)
                | DefKind::Property(member)
                | DefKind::Constructor(member) => {
                    !self.is_public_api(member)
                        || self
                            .member(member)
                            .is_some_and(|found| found.visibility == Visibility::Protected)
                }
                DefKind::Type(class) => !self.is_public_class(class),
                _ => false,
            };
            if hidden {
                return Err(invalid(
                    "the function is public and inline, and the value names a declaration that \
                     isn't public",
                ));
            }
        }
        Ok(())
    }

    /// Whether the value only calls the inline parameters before it, and
    /// calls them where the compiler can copy their body to.
    fn reads_inline_parameters_in_place(&self, added: &Added<'_>) -> Result<(), Refusal> {
        for (index, parameter) in self.declaration.item.params[..added.index]
            .iter()
            .enumerate()
        {
            let ty = self
                .detached
                .body
                .body
                .params
                .get(index)
                .and_then(|&pat| self.type_of_parameter(pat));
            if !self.takes_inline(parameter.modifiers, ty) {
                continue;
            }
            let crosses = parameter.modifiers.contains(Modifiers::CROSSINLINE);
            let name = parameter.name.as_str();
            let in_place = tokens(&self.node)
                .filter(|token| may_read(token, name))
                .all(|token| {
                    let call = token.parent().and_then(|name| {
                        let callee = name
                            .ancestors()
                            .take_while(|node| node.text_range() == name.text_range())
                            .last()?;
                        callee.parent().filter(|call| {
                            call.kind() == KT_CALL_EXPR && call.first_child() == Some(callee)
                        })
                    });
                    call.is_some_and(|call| {
                        crosses
                            || self
                                .around(&call)
                                .filter(|outer| {
                                    matches!(
                                        outer.kind(),
                                        KT_LAMBDA_EXPR | KT_ANONYMOUS_FUN_EXPR | KT_FUN_DECL
                                    )
                                })
                                .all(|lambda| self.is_inlined(&lambda))
                    })
                });
            if !in_place {
                return Err(invalid(format_smolstr!(
                    "the inline parameter `{name}` can only be called where it is inlined"
                )));
            }
        }
        Ok(())
    }

    /// Whether a function-typed parameter with `modifiers` is inlined.
    fn takes_inline(&self, modifiers: Modifiers, ty: Option<Type<'db>>) -> bool {
        !modifiers.contains(Modifiers::NOINLINE)
            && ty.is_some_and(|ty| {
                vlie_inference_bodies::is_kotlin_function_type(self.declaration.db, ty)
            })
    }

    /// Whether `lambda` is an argument that the call around it inlines.
    fn is_inlined(&self, lambda: &SyntaxNode) -> bool {
        let body = &self.detached.body;
        let start = rowan::TextSize::default();
        let Some(lambda) = body.source_map.expr_for_node(lambda, start) else {
            return false;
        };
        body.body.exprs.iter().any(|(call, expr)| {
            let Expr::Call { args, .. } = expr else {
                return false;
            };
            let Some(argument) = args.iter().position(|&argument| argument == lambda) else {
                return false;
            };
            let selected =
                self.types
                    .call_resolutions
                    .get(call)
                    .and_then(|target| match target.kind {
                        DefKind::Function(member) => {
                            Some(InlineCallee::Function(member.owner, member.index))
                        }
                        _ => None,
                    });
            let kind = vlie_inference_bodies::inline_argument_kind(
                self.declaration.db,
                self.declaration.file.file_id(self.declaration.db),
                body,
                call,
                argument,
                selected,
                |expr| self.types.expr_types.get(expr),
            );
            kind == Some(InlineParamKind::Inline)
        })
    }

    /// Whether code outside the module can name `member`: it and each class
    /// around it is public or protected, or published to inline functions.
    fn is_public_api(&self, member: MemberId<'db>) -> bool {
        self.member(member).is_none_or(|found| {
            is_published(found.visibility, &found.annotations) && self.is_public_class(member.owner)
        })
    }

    fn is_public_class(&self, class: TypeId<'db>) -> bool {
        let (db, view) = (self.declaration.db, self.declaration.view);
        std::iter::successors(Some(class), |&class| {
            vlie_declaration_index::enclosing_class_type_id_in(db, view, class)
        })
        .all(|class| {
            let decl = type_decl(db, view, class);
            is_published(decl.visibility(db), &decl.annotations(db))
        })
    }

    fn member(&self, member: MemberId<'db>) -> Option<vlie_declaration_types::MemberDecl> {
        let db = self.declaration.db;
        type_decl(db, self.declaration.view, member.owner).member(db, member.index)
    }

    fn node_of(&self, expr: ExprId<'db>) -> Option<SyntaxNode> {
        let root = self.node.ancestors().last()?;
        self.detached
            .body
            .source_map
            .expr_node(expr, &root, rowan::TextSize::default())
    }

    /// The nodes of the value around `node`, innermost first.
    fn around(&self, node: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> + use<> {
        let within = self.node.text_range();
        node.ancestors()
            .skip(1)
            .take_while(move |outer| within.contains_range(outer.text_range()))
    }

    fn type_of(&self, node: &SyntaxNode) -> Option<Type<'db>> {
        let expr = self
            .detached
            .body
            .source_map
            .expr_for_node(node, rowan::TextSize::default())?;
        self.types.expr_types.get(expr)
    }

    fn type_of_parameter(&self, pat: PatId<'db>) -> Option<Type<'db>> {
        let Pat::Bind { binding, .. } = self.detached.body.body.pats[pat] else {
            return None;
        };
        self.types.binding_types.get(binding).copied()
    }
}

impl Added<'_> {
    /// The type of the parameter, which is that of the variable in `value`.
    fn written_type<'db>(&self, value: &Value<'_, 'db>) -> Option<Type<'db>> {
        let body = &value.detached.body.body;
        if let Some(root) = body.body_expr
            && let Expr::Block { stmts, .. } = &body.exprs[root]
        {
            for stmt in stmts.iter().rev() {
                if let vlie_hir_queries::Stmt::Let { pat, .. } = &body.stmts[*stmt]
                    && let Pat::Bind { binding, .. } = body.pats[*pat]
                    && body.bindings[binding].name == self.name
                {
                    return value.types.binding_types.get(binding).copied();
                }
            }
        }
        let (binding, _) = body
            .bindings
            .iter()
            .filter(|(_, local)| local.name == self.name)
            .min_by_key(|(id, _)| id.into_raw())?;
        value.types.binding_types.get(binding).copied()
    }
}

fn unknown() -> Refusal {
    invalid("its type isn't known")
}

/// The source of `parameter` up to the end of its type.
fn without_default(parameter: &SyntaxNode) -> String {
    let start = parameter.text_range().start();
    let end = parameter
        .children()
        .find(|node| WRITTEN_TYPES.contains(&node.kind()))
        .map_or(parameter.text_range().end(), |ty| ty.text_range().end());
    parameter.text().slice(..end - start).to_string()
}

fn is_published(visibility: Visibility, annotations: &[vlie_item_tree::Annotation]) -> bool {
    matches!(visibility, Visibility::Public | Visibility::Protected)
        || annotations
            .iter()
            .any(|annotation| annotation.simple_name_is("PublishedApi"))
}

fn is_suspending(db: &dyn vlie_salsa::Db, ty: Type<'_>) -> bool {
    match ty.kind(db) {
        TypeKind::Function { suspend, .. } => *suspend,
        TypeKind::Applied { base, .. } => is_suspend_class(db, *base),
        _ => false,
    }
}

/// Whether `class` is a `kotlin.coroutines.SuspendFunctionN`.
fn is_suspend_class(db: &dyn vlie_salsa::Db, class: TypeId<'_>) -> bool {
    let fqn = class.fqn(db);
    fqn.package == "kotlin.coroutines"
        && matches!(&fqn.class_path[..], [name] if name.starts_with("SuspendFunction"))
}
