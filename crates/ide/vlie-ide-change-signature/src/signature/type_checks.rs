// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether code still compiles once a parameter or the result has another
//! type: the arguments of each call, the uses of its result, what each body
//! returns, and what it does with a retyped parameter.
//!
//! A use whose requirement isn't known here refuses the change.

use smol_str::{SmolStr, format_smolstr};
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{DefKind, MemberId};
use vlie_inference_bodies::SubtypeChecker;
use vlie_item_tree::TypeRef;
use vlie_name_resolution::constant::body_constants;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::positioning::significant_range;
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_syntax_kind::SyntaxKind::{self, *};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

use super::after::inside;
use super::clash::{
    ParamSource, ResolvedReturn, ResolvedSignature, erasures_equal, existing_erased_params,
};
use super::default_reader::{operator, promoted};
use super::exceptions::running;
use super::family::{FamilyMember, member_imports, value_parameter_nodes};
use super::type_vars;
use crate::access::Access;
use crate::implementation::{all_supertypes, class_of};
use crate::navigation::{header_name, symbol_at, symbol_view, type_decl};
use crate::refactor::change_signature::call::Call;
use crate::refactor::change_signature::hoist::spread;
use crate::refactor::change_signature::{Refusal, conflicts};
use crate::refactor::extract::expression_site;
use crate::references::ReferenceKind;

/// The code of one file as the changed types are checked in it.
pub(super) struct TypeChecks<'a, 'db> {
    db: &'db VlieDatabase,
    file: SourceFile,
    root: &'a SyntaxNode,
    view: ClassViewKey<'db>,
    kotlin: bool,
    family: &'a [FamilyMember<'db>],
    sig: &'a ResolvedSignature<'db>,
    checker: SubtypeChecker<'db>,
}

fn is_numeric(kind: PrimitiveType) -> bool {
    kind != PrimitiveType::Boolean
}

impl<'a, 'db> TypeChecks<'a, 'db> {
    pub(super) fn new(
        db: &'db VlieDatabase,
        file: SourceFile,
        root: &'a SyntaxNode,
        family: &'a [FamilyMember<'db>],
        sig: &'a ResolvedSignature<'db>,
    ) -> Self {
        let view = symbol_view(db, file);
        Self {
            db,
            file,
            root,
            view,
            kotlin: file.language(db).is_kotlin(),
            family,
            sig,
            checker: SubtypeChecker::new(db, view),
        }
    }

    fn type_of(&self, node: &SyntaxNode) -> Option<Type<'db>> {
        let range = significant_range(self.root, node.text_range());
        crate::expression_types::expression_type(self.db, self.file, range)
    }

    /// Where `node` is, for a message.
    fn place(&self, node: &SyntaxNode) -> SmolStr {
        let start = significant_range(self.root, node.text_range()).start();
        super::names::place(self.db, self.file, start)
    }

    fn primitive(&self, ty: Type<'db>) -> Option<PrimitiveType> {
        vlie_inference_bodies::primitive_of(self.db, ty)
    }

    /// Whether a value of type `from` can go where `to` is expected. Kotlin
    /// converts no number to another type.
    fn converts(&mut self, from: Type<'db>, to: Type<'db>) -> bool {
        if self.kotlin
            && let (Some(from), Some(to)) = (self.primitive(from), self.primitive(to))
        {
            return from == to;
        }
        type_vars::converts(self.db, self.view, &mut self.checker, from, to)
    }

    /// Whether every use of a value of type `old` takes one of type `new`.
    fn replaces(&mut self, new: Type<'db>, old: Type<'db>) -> bool {
        new == old
            || self.primitive(new).is_none()
                && self.primitive(old).is_none()
                && type_vars::converts(self.db, self.view, &mut self.checker, new, old)
    }

    /// Checks that each argument of `call` for a retyped parameter converts
    /// to its new type.
    ///
    /// # Errors
    /// Returns [`Refusal::InvalidOption`] naming the place of one that doesn't,
    /// or that would become the array of all elements.
    pub(super) fn check_arguments(&mut self, call: &Call) -> Result<(), Refusal> {
        let db = self.db;
        for param in &self.sig.params {
            let ParamSource::Existing(old) = param.source else {
                continue;
            };
            if !param.type_changed && !param.vararg_changed {
                continue;
            }
            let old_element = self.sig.old_param_types.get(old).copied().flatten();
            let Some(element) = self.sig.element_type(param) else {
                return Err(Refusal::UnrepresentableType);
            };
            let was_vararg = self.sig.old_param_varargs[old];
            let array = inside(db, element, true);
            let arguments: Vec<_> = call
                .arguments
                .iter()
                .filter(|argument| argument.parameter == Some(old))
                .collect();
            if !param.is_vararg
                && was_vararg
                && (arguments.len() != 1 || spread(&arguments[0].value).is_some())
            {
                return Err(Refusal::InvalidOption(format_smolstr!(
                    "the call at {} passes other than one argument for `{}`; change that call \
                     first",
                    self.place(&call.node),
                    self.sig.old_param_names[old]
                )));
            }
            let alone = arguments.len() == 1;
            for argument in arguments {
                let spreads = spread(&argument.value);
                let value = spreads.as_ref().unwrap_or(&argument.value);
                let Some(actual) = self.argument_type(value) else {
                    return Err(self.unfit(value, "an argument"));
                };
                let fits = if spreads.is_some() {
                    let actual = if self.kotlin {
                        vlie_inference_bodies::type_node_for_java_source(db, actual, false)
                    } else {
                        actual
                    };
                    self.converts(actual, array)
                } else if param.is_vararg {
                    // Java passes one array as all the elements.
                    let whole = !self.kotlin && alone && self.converts(actual, array);
                    let old_array =
                        old_element.is_some_and(|ty| matches!(ty.kind(db), TypeKind::Array(_)));
                    if whole && !was_vararg && !old_array {
                        return Err(Refusal::InvalidOption(format_smolstr!(
                            "the argument at {} would be the array of all elements; cast it to \
                             the element type first",
                            self.place(value)
                        )));
                    }
                    whole || self.converts(actual, element)
                } else {
                    self.converts(actual, element)
                };
                if !fits {
                    return Err(self.unfit(value, "an argument"));
                }
            }
        }
        Ok(())
    }

    /// The type of an argument or a returned value after the change. An
    /// integer constant of Kotlin has the type that its value and the new
    /// type give it.
    fn argument_type(&self, value: &SyntaxNode) -> Option<Type<'db>> {
        let range = significant_range(self.root, value.text_range());
        self.sig.after.type_at(self.db, self.file, range)
    }

    fn unfit(&self, node: &SyntaxNode, what: &str) -> Refusal {
        Refusal::InvalidOption(format_smolstr!(
            "{what} at {} doesn't fit the new type; change that code first",
            self.place(node)
        ))
    }

    /// Checks that the code around `call` can use its new result.
    ///
    /// # Errors
    /// Returns [`Refusal::InvalidOption`] naming the place where it can't.
    pub(super) fn check_result(&mut self, call: &SyntaxNode) -> Result<(), Refusal> {
        let Some(result) = &self.sig.return_type else {
            return Ok(());
        };
        let fits = match result {
            _ if self.is_statement(call) => true,
            ResolvedReturn::Void => false,
            // Java uses a `void` call only as a statement or a lambda body.
            ResolvedReturn::Type(_) if self.sig.old_is_void && !self.kotlin => true,
            ResolvedReturn::Type(semantic) => {
                !semantic.has_type_param(self.db) && self.takes(call, *semantic)
            }
        };
        if fits {
            Ok(())
        } else {
            Err(self.unfit(call, "a use of the result"))
        }
    }

    /// Whether the value of `node` is left unused.
    fn is_statement(&self, node: &SyntaxNode) -> bool {
        node.parent().is_some_and(|parent| match parent.kind() {
            EXPR_STMT => true,
            KT_BLOCK => {
                parent.last_child().as_ref() != Some(node)
                    || parent.parent().is_some_and(|holder| {
                        matches!(
                            holder.kind(),
                            KT_FUN_DECL
                                | KT_FOR_STMT
                                | KT_WHILE_STMT
                                | KT_DO_WHILE_STMT
                                | KT_INIT_BLOCK
                                | KT_SECONDARY_CONSTRUCTOR
                                | KT_FINALLY_CLAUSE
                        )
                    })
            }
            _ => false,
        })
    }

    /// Whether the code around `node` takes a value of type `new` in place of
    /// the one that `node` has.
    fn takes(&mut self, node: &SyntaxNode, new: Type<'db>) -> bool {
        let db = self.db;
        let (mut node, mut new) = (node.clone(), new);
        while let Some(parent) = node.parent() {
            let old = self.type_of(&node);
            if old.is_some_and(|old| self.replaces(new, old)) || self.is_statement(&node) {
                return true;
            }
            let number = self.primitive(new).filter(|&kind| is_numeric(kind));
            match parent.kind() {
                PAREN_EXPR | KT_PAREN_EXPR => {}
                UNARY_EXPR | KT_UNARY_EXPR | POSTFIX_EXPR | KT_POSTFIX_EXPR => {
                    let Some(kind) = number else {
                        return false;
                    };
                    match operator(&parent) {
                        PLUS | MINUS | TILDE => {
                            new = self.number(promoted(kind, PrimitiveType::Int));
                        }
                        PLUS_PLUS | MINUS_MINUS => return true,
                        _ => return false,
                    }
                }
                BINARY_EXPR | KT_BINARY_EXPR => {
                    let Some(other) = parent.children().find(|c| *c != node) else {
                        return false;
                    };
                    let Some(other) = self.type_of(&other) else {
                        return false;
                    };
                    match self.combined(operator(&parent), new, other) {
                        Combined::Same => return true,
                        Combined::Changed(ty) => new = ty,
                        Combined::Invalid => return false,
                    }
                }
                CAST_EXPR => {
                    let Some(target) = self.type_of(&parent) else {
                        return false;
                    };
                    let both = number.is_some() && self.primitive(target).is_some_and(is_numeric);
                    return both
                        || self.checker.is_assignable(new, target)
                        || self.checker.is_assignable(target, new);
                }
                ARG_LIST | KT_VALUE_ARG => return self.argument_takes(&parent, &node, new),
                STRING_TEMPLATE_PART | KT_STRING_TEMPLATE_EXPR => return true,
                RETURN_STMT | KT_JUMP_EXPR | KT_FUN_DECL => return self.returns(&parent, new),
                DECLARATOR | KT_PROPERTY_DECL => {
                    return self
                        .declared(&parent)
                        .is_some_and(|target| self.converts(new, target));
                }
                ASSIGN_EXPR | KT_ASSIGNMENT_STMT => return self.assigns(&parent, &node, new),
                FIELD_ACCESS_EXPR | KT_DOT_EXPR | KT_SAFE_ACCESS_EXPR => {
                    return self.has_member(&parent, new);
                }
                ARRAY_ACCESS_EXPR => {
                    let index = parent.first_child().as_ref() != Some(&node);
                    return index
                        && number.is_some_and(|kind| {
                            promoted(kind, PrimitiveType::Int) == PrimitiveType::Int
                        });
                }
                INSTANCEOF_EXPR => return !matches!(new.kind(db), TypeKind::Primitive(_)),
                _ => return false,
            }
            node = parent;
        }
        false
    }

    fn number(&self, kind: PrimitiveType) -> Type<'db> {
        Type::new(self.db, TypeKind::Primitive(kind), Nullability::NotNull)
    }

    /// The result of `operator` on `new` and `other`.
    fn combined(
        &mut self,
        operator: SyntaxKind,
        new: Type<'db>,
        other: Type<'db>,
    ) -> Combined<'db> {
        let db = self.db;
        let is_string = |ty: Type<'db>| {
            matches!(ty.kind(db), TypeKind::Applied { base, .. }
                if base.fqn(db).class_path.join(".") == "String")
        };
        let numbers = match (self.primitive(new), self.primitive(other)) {
            (Some(a), Some(b)) if is_numeric(a) && is_numeric(b) => Some((a, b)),
            _ => None,
        };
        match (operator, numbers) {
            (PLUS, None) if is_string(other) => Combined::Same,
            (PLUS | MINUS | STAR | SLASH | PERCENT, Some((a, b))) => {
                Combined::Changed(self.number(promoted(a, b)))
            }
            (AMP | PIPE | CARET, Some((a, b))) if !self.kotlin => match promoted(a, b) {
                whole @ (PrimitiveType::Int | PrimitiveType::Long) => {
                    Combined::Changed(self.number(whole))
                }
                _ => Combined::Invalid,
            },
            (LT | GT | LT_EQ | GT_EQ, Some(_)) => Combined::Same,
            (EQ_EQ | BANG_EQ, Some((a, b))) if !self.kotlin || a == b => Combined::Same,
            (EQ_EQ | BANG_EQ, None)
                if self.checker.is_assignable(new, other)
                    || self.checker.is_assignable(other, new) =>
            {
                Combined::Same
            }
            _ => Combined::Invalid,
        }
    }

    /// Whether the call around the argument `node` takes `new` for it.
    fn argument_takes(&mut self, holder: &SyntaxNode, node: &SyntaxNode, new: Type<'db>) -> bool {
        let Some(call) = holder
            .ancestors()
            .find(|n| matches!(n.kind(), CALL_EXPR | NEW_EXPR | KT_CALL_EXPR))
        else {
            return false;
        };
        let position = if holder.kind() == KT_VALUE_ARG {
            holder
                .parent()
                .and_then(|list| list.children().position(|c| c == *holder))
        } else {
            holder.children().position(|c| c == *node)
        };
        let Some(position) = position else {
            return false;
        };
        let start = significant_range(self.root, call.text_range()).start();
        let access = Access::at(self.db, self.file, self.root, start);
        let resolution = crate::signature::call_resolution(&access, call.text_range());
        let Some(crate::signature::Call::Members(found)) = resolution else {
            return false;
        };
        if found
            .resolved
            .is_some_and(|called| self.family.iter().any(|m| m.member == called))
        {
            // The arguments of the changed function are checked with its call.
            return true;
        }
        let named_label = (holder.kind() == KT_VALUE_ARG)
            .then(|| crate::refactor::change_signature::call::label(holder))
            .flatten();
        found.overloads.into_iter().any(|member| {
            let written =
                crate::moniker::param_type_refs(self.db, access.view, member.owner, member.index);
            let imports = member_imports(self.db, member, self.file);
            let member_decl = crate::navigation::type_decl(self.db, access.view, member.owner)
                .member(self.db, member.index);
            let is_vararg = !written.is_empty()
                && member_decl.as_ref().is_some_and(|decl| {
                    decl.modifiers.contains(vlie_item_tree::Modifiers::VARARG)
                        || match &decl.kind {
                            vlie_declaration_types::MemberDeclKind::Method { params, .. }
                            | vlie_declaration_types::MemberDeclKind::Constructor { params } => {
                                params.last().is_some_and(|p| p.is_vararg)
                            }
                            _ => false,
                        }
                });
            let param_index = if let Some((label, _)) = named_label.as_ref() {
                member_decl.and_then(|decl| match &decl.kind {
                    vlie_declaration_types::MemberDeclKind::Method { params, .. }
                    | vlie_declaration_types::MemberDeclKind::Constructor { params } => params
                        .iter()
                        .position(|param| param.name.as_str() == label.as_str()),
                    _ => None,
                })
            } else if position < written.len() {
                Some(position)
            } else if is_vararg {
                Some(written.len() - 1)
            } else {
                None
            };
            let Some(param_index) = param_index else {
                return false;
            };
            written.get(param_index).is_some_and(|written_ref| {
                vlie_inference_bodies::resolve_member_type_ref(
                    self.db,
                    &imports,
                    member.owner,
                    member.index,
                    written_ref,
                )
                .is_some_and(|target| {
                    if is_vararg && param_index + 1 == written.len() {
                        match target.kind(self.db) {
                            TypeKind::Array(elem) => {
                                self.converts(new, *elem)
                                    || (position + 1 == written.len() && self.converts(new, target))
                            }
                            _ => self.converts(new, target),
                        }
                    } else {
                        self.converts(new, target)
                    }
                })
            })
        })
    }

    /// Whether the function around the `return` or the expression body
    /// `node` can return a value of type `new`.
    fn returns(&mut self, node: &SyntaxNode, new: Type<'db>) -> bool {
        let db = self.db;
        let Some(function) = node.ancestors().find(|n| {
            matches!(
                n.kind(),
                METHOD_DECL | LAMBDA_EXPR | KT_FUN_DECL | KT_LAMBDA_EXPR | KT_ANONYMOUS_FUN_EXPR
            )
        }) else {
            return false;
        };
        if !matches!(function.kind(), METHOD_DECL | KT_FUN_DECL) {
            return false;
        }
        let member = self.family.iter().find(|member| {
            member.file == self.file
                && member
                    .cst_node(db)
                    .is_some_and(|n| n.text_range() == function.text_range())
        });
        let target = match (member, &self.sig.return_type) {
            (Some(member), Some(ResolvedReturn::Type(semantic))) => {
                self.sig.adapt(db, member, *semantic)
            }
            (Some(_), Some(ResolvedReturn::Void)) => None,
            (_, _) => {
                let symbol = header_name(&function)
                    .and_then(|name| symbol_at(db, self.file, name.text_range().start()));
                let Some(DefKind::Function(member)) = symbol else {
                    return false;
                };
                super::family::member_function_item(db, member)
                    .and_then(|item| item.return_type)
                    .and_then(|written| {
                        let fim = vlie_name_resolution::file_import_map(db, self.file);
                        vlie_inference_bodies::resolve_member_type_ref(
                            db,
                            &fim,
                            member.owner,
                            member.index,
                            &written,
                        )
                    })
            }
        };
        target.is_some_and(|target| self.converts(new, target))
    }

    /// The type a variable declaration writes, or `None` for an inferred one.
    fn declared(&self, node: &SyntaxNode) -> Option<Type<'db>> {
        let holder = if node.kind() == DECLARATOR {
            node.parent()?
        } else {
            node.clone()
        };
        if node.children().any(|c| c.kind() == DIMENSIONS) {
            return None;
        }
        let written = holder.children().find(|c| {
            matches!(
                c.kind(),
                CLASS_TYPE | PRIMITIVE_TYPE | ARRAY_TYPE | KT_USER_TYPE | KT_NULLABLE_TYPE
            )
        })?;
        let reference = if self.kotlin {
            vlie_item_tree::kotlin_type_ref(&written)
        } else {
            vlie_item_tree::java_type_ref(&written)
        };
        let start = significant_range(self.root, node.text_range()).start();
        let owner = Access::at(self.db, self.file, self.root, start)
            .classes
            .first()
            .copied();
        let fim = vlie_name_resolution::file_import_map(self.db, self.file);
        let ty =
            vlie_inference_bodies::resolve_type_ref_with_owner(self.db, &fim, &reference, owner);
        (!ty.has_error(self.db)).then_some(ty)
    }

    fn assigns(&mut self, parent: &SyntaxNode, node: &SyntaxNode, new: Type<'db>) -> bool {
        let Some(target) = parent.first_child() else {
            return false;
        };
        let written = target == *node;
        let Some(other) = (if written {
            parent.last_child()
        } else {
            Some(target)
        }) else {
            return false;
        };
        let Some(other) = self.type_of(&other) else {
            return false;
        };
        if operator(parent) != EQ {
            // A compound assignment casts its result back (JLS 15.26.2).
            return !self.kotlin
                && self.primitive(new).is_some_and(is_numeric)
                && self.primitive(other).is_some_and(is_numeric);
        }
        if written {
            self.converts(other, new)
        } else {
            self.converts(new, other)
        }
    }

    /// Whether `new` has the member that `access` names on the old value, or
    /// the method that this one overrides, with the same result.
    fn has_member(&self, access: &SyntaxNode, new: Type<'db>) -> bool {
        let symbol = access
            .last_child()
            .map(|name| significant_range(self.root, name.text_range()).start())
            .and_then(|at| symbol_at(self.db, self.file, at));
        let (Some(symbol), Some(class)) = (symbol, class_of(self.db, new)) else {
            return false;
        };
        let Some(owner) = vlie_analysis_symbols::symbol::owner_of(&symbol) else {
            return false;
        };
        let mut classes = vec![class];
        classes.extend(all_supertypes(self.db, self.view, class));
        if classes.contains(&owner) {
            return true;
        }
        let DefKind::Function(method) = symbol else {
            return false;
        };
        // A result that depends on the type arguments isn't compared.
        let result = |method: MemberId<'db>| {
            type_decl(self.db, self.view, method.owner)
                .member_type_ref(self.db, method.index)
                .filter(|ty| matches!(ty, TypeRef::Primitive(_)))
        };
        let Some(name) = type_decl(self.db, self.view, method.owner)
            .member(self.db, method.index)
            .map(|member| member.name)
        else {
            return false;
        };
        let erased = |method: MemberId<'db>| {
            existing_erased_params(self.db, self.view, method.owner, method.index)
        };
        let (old_result, parameters) = (result(method), erased(method));
        let above = all_supertypes(self.db, self.view, owner);
        old_result.is_some()
            && classes
                .iter()
                .filter(|class| above.contains(class))
                .any(|&class| {
                    conflicts::methods(self.db, self.view, class, name.as_str())
                        .into_iter()
                        .any(|other| {
                            result(other) == old_result
                                && erasures_equal(&erased(other), &parameters)
                        })
                })
    }

    /// Checks the body of `member`, a declaration of this file.
    ///
    /// # Errors
    /// Returns [`Refusal::InvalidOption`] naming the place that doesn't fit
    /// the new signature.
    pub(super) fn check_body(&mut self, member: &FamilyMember<'db>) -> Result<(), Refusal> {
        let node = member.cst_node(self.db).ok_or(Refusal::SyntaxError)?;
        let (list, params) = value_parameter_nodes(&node).ok_or(Refusal::SyntaxError)?;
        let Some(body) = node
            .children()
            .filter(|c| !c.kind().is_trivia())
            .last()
            .filter(|c| {
                c.text_range().start() >= list.text_range().end()
                    && !matches!(c.kind(), THROWS_LIST | DIMENSIONS)
                    && (matches!(c.kind(), BLOCK | KT_BLOCK)
                        || node.children_with_tokens().any(|t| {
                            t.kind() == EQ && t.text_range().start() >= list.text_range().end()
                        }))
            })
        else {
            return Ok(());
        };
        self.check_returned(member, &body)?;
        self.check_parameters(member, &params, &body)
    }

    /// Checks what `body` returns against the new result of `member`.
    fn check_returned(
        &mut self,
        member: &FamilyMember<'db>,
        body: &SyntaxNode,
    ) -> Result<(), Refusal> {
        let Some(result) = &self.sig.return_type else {
            return Ok(());
        };
        let block = matches!(body.kind(), BLOCK | KT_BLOCK);
        let values: Vec<(SyntaxNode, Option<SyntaxNode>)> = if block {
            running(body)
                .into_iter()
                .filter(|n| {
                    n.kind() == RETURN_STMT
                        || n.kind() == KT_JUMP_EXPR
                            && n.children_with_tokens().any(|t| t.kind() == KT_RETURN_KW)
                })
                .map(|n| {
                    let value = n.children().find(|c| c.kind() != KT_LABEL);
                    (n, value)
                })
                .collect()
        } else {
            vec![(body.clone(), Some(body.clone()))]
        };
        let ResolvedReturn::Type(semantic) = result else {
            return match values.iter().find(|(_, value)| value.is_some()) {
                Some((at, _)) => Err(self.unfit(at, "a `return`")),
                None => Ok(()),
            };
        };
        let new = self
            .sig
            .adapt(self.db, member, *semantic)
            .ok_or(Refusal::UnrepresentableType)?;
        let throws = |n: &SyntaxNode| {
            n.kind() == THROW_STMT
                || n.kind() == KT_JUMP_EXPR
                    && n.children_with_tokens().any(|t| t.kind() == KT_THROW_KW)
        };
        if self.sig.old_is_void && block && !body.last_child().as_ref().is_some_and(throws) {
            return Err(self.unfit(body, "the end of the body"));
        }
        for (at, value) in values {
            let fits = value.is_some_and(|value| {
                self.is_family_call(&value)
                    || self.is_narrow_constant(&value, new)
                    || self
                        .argument_type(&value)
                        .is_some_and(|ty| self.converts(ty, new))
            });
            if !fits {
                return Err(self.unfit(&at, "a `return`"));
            }
        }
        Ok(())
    }

    fn is_family_call(&self, value: &SyntaxNode) -> bool {
        matches!(value.kind(), CALL_EXPR | KT_CALL_EXPR)
            && value
                .first_child()
                .and_then(|callee| callee.last_token())
                .and_then(|name| symbol_at(self.db, self.file, name.text_range().start()))
                .is_some_and(|symbol| self.family.iter().any(|m| m.symbol == symbol))
    }

    /// Whether `value` is a constant that a `return` narrows to `target`, or
    /// to the primitive type that `target` boxes, as its value fits (JLS 5.2).
    fn is_narrow_constant(&self, value: &SyntaxNode, target: Type<'db>) -> bool {
        let db = self.db;
        let boxed = || vlie_inference_bodies::boxed_primitive_of(db, class_of(db, target)?);
        let Some(narrow @ (PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char)) =
            self.primitive(target).or_else(boxed)
        else {
            return false;
        };
        expression_site(db, self.file, value).is_some_and(|(func, expr)| {
            body_constants(db, func)
                .get(expr)
                .is_some_and(|constant| constant.fits(narrow))
        })
    }

    /// Checks each use of a retyped parameter in `body`.
    fn check_parameters(
        &mut self,
        member: &FamilyMember<'db>,
        params: &[SyntaxNode],
        body: &SyntaxNode,
    ) -> Result<(), Refusal> {
        let db = self.db;
        let references = crate::file_references(db, self.file);
        for param in &self.sig.params {
            let ParamSource::Existing(index) = param.source else {
                continue;
            };
            let old_element = self.sig.old_param_types.get(index).copied().flatten();
            let (true, Some(old), Some(element)) = (
                param.type_changed || param.vararg_changed,
                old_element,
                self.sig.element_type(param),
            ) else {
                continue;
            };
            let adapt = |ty| self.sig.adapt(db, member, ty);
            let (Some(old), Some(element)) = (adapt(old), adapt(element)) else {
                return Err(Refusal::UnrepresentableType);
            };
            let old = inside(db, old, self.sig.old_param_varargs[index]);
            let new = inside(db, element, param.is_vararg);
            if self.replaces(new, old) {
                continue;
            }
            let Some(symbol) = params
                .get(index)
                .and_then(header_name)
                .and_then(|name| symbol_at(db, self.file, name.text_range().start()))
            else {
                continue;
            };
            for &(range, kind) in references.of(&symbol) {
                if kind == ReferenceKind::Declaration || !body.text_range().contains_range(range) {
                    continue;
                }
                let used = self
                    .root
                    .covering_element(range)
                    .ancestors()
                    .find(|n| matches!(n.kind(), NAME_EXPR | KT_NAME_EXPR));
                let Some(used) = used else {
                    continue;
                };
                if !self.takes(&used, new) {
                    return Err(self.unfit(&used, "a use of the parameter"));
                }
            }
        }
        Ok(())
    }
}

/// What an operator makes of an operand's new type.
enum Combined<'db> {
    /// The result that it had.
    Same,
    Changed(Type<'db>),
    Invalid,
}
