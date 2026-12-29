// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K18002 `KInapplicableOperatorModifier` (SPC-1690): an `operator` modifier
//! on a function whose declaration its convention rules out, as kotlinc's
//! `OperatorFunctionChecks` reads it.
//!
//! The rule reads the written signature, and the inferred return type of an
//! expression body, which is why it runs in this tier. A type that doesn't
//! resolve leaves the rules that read it unjudged.

use std::cell::OnceCell;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::TypeRef;
use vlie_hir::FunctionLoc;
use vlie_infer::SubtypeChecker;
use vlie_parser::SyntaxNode;
use vlie_resolve::ConventionName;
use vlie_salsa::{TypeId, WellKnownType};
use vlie_types::{Nullability, PrimitiveType, Type, TypeKind};

use crate::hir::HirFileCheck;
use crate::semantic::kotlin::modifiers::{has_modifier, modifier_range};
use crate::semantic::SemanticContext;
use crate::semantic::kotlin::resolution::in_scope_type_param_names;

/// The check that reports K18002 on each `operator` function whose
/// declaration isn't one its convention can call.
pub struct InapplicableOperatorModifier;

impl HirFileCheck for InapplicableOperatorModifier {
    fn name(&self) -> &'static str {
        "KotlinInapplicableOperatorModifier"
    }

    fn kinds(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KInapplicableOperatorModifier]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        let bodies = OnceCell::new();
        for node in cx.cst_root().descendants() {
            if node.kind() != SyntaxKind::KT_FUN_DECL {
                continue;
            }
            let Some(modifier) = modifier_range(&node, "operator") else {
                continue;
            };
            let Some(name) = function_name(&node) else {
                continue;
            };
            let declaration = Declaration::new(cx, &node, &bodies);
            if let Some(reason) = declaration.violation(&name) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KInapplicableOperatorModifier,
                    modifier,
                    [name, SmolStr::new(reason)],
                ));
            }
        }
    }
}

/// A type the signature states, as far as the rules tell types apart.
enum Read<'db> {
    /// A class type, `nullable` as it is written.
    Class { ty: Type<'db>, nullable: bool },
    /// A type parameter.
    Variable { nullable: bool },
    /// A function type.
    Function,
    /// A type that doesn't resolve.
    Unknown,
}

impl<'db> Read<'db> {
    /// Whether this is the class `class`, not nullable. `None` when the type
    /// isn't known.
    fn is(&self, db: &'db dyn vlie_salsa::Db, class: WellKnownType) -> Option<bool> {
        match self {
            Read::Unknown => None,
            Read::Class { ty, nullable } => Some(
                !nullable
                    && match ty.kind(db) {
                        TypeKind::Unit => class == WellKnownType::KotlinUnit,
                        TypeKind::Primitive(primitive) => matches!(
                            (primitive, class),
                            (PrimitiveType::Int, WellKnownType::KotlinInt)
                                | (PrimitiveType::Boolean, WellKnownType::KotlinBoolean)
                        ),
                        TypeKind::Applied { base, .. } => base.is(db, class),
                        _ => false,
                    },
            ),
            Read::Variable { .. } | Read::Function => Some(false),
        }
    }
}

/// The bodies of the file's functions by the range of their declarations.
type Bodies<'db> = OnceCell<FxHashMap<rowan::TextRange, FunctionLoc<'db>>>;

/// One `operator` function declaration.
struct Declaration<'a, 'db> {
    cx: &'a SemanticContext<'db>,
    node: &'a SyntaxNode,
    params: Vec<SyntaxNode>,
    bodies: &'a Bodies<'db>,
}

impl<'a, 'db> Declaration<'a, 'db> {
    fn new(cx: &'a SemanticContext<'db>, node: &'a SyntaxNode, bodies: &'a Bodies<'db>) -> Self {
        let params = node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
            .flat_map(|list| list.children())
            .filter(|c| c.kind() == SyntaxKind::KT_PARAM)
            .collect();
        Self {
            cx,
            node,
            params,
            bodies,
        }
    }

    /// Why the convention `name` can't call this declaration, the first of
    /// kotlinc's checks that fails.
    fn violation(&self, name: &str) -> Option<&'static str> {
        use ConventionName as C;
        let Some(convention) = ConventionName::from_name(name) else {
            return if is_component(name) {
                self.member_or_extension().or_else(|| self.no_parameters())
            } else if name == "equals" {
                self.equals()
            } else if name == "of" {
                // Collection literals are an experimental feature, which
                // kotlinc reports as such.
                None
            } else {
                Some("illegal function name")
            };
        };
        match convention {
            C::Mod | C::ModAssign => Some("illegal function name"),
            C::Get => self
                .member_or_extension()
                .or_else(|| (self.params.is_empty()).then_some("must have at least 1 value parameter")),
            C::Set => self.member_or_extension().or_else(|| self.set_parameters()),
            C::GetValue => self.delegate(2, "must have at least 2 value parameters"),
            C::SetValue => self.delegate(3, "must have at least 3 value parameters"),
            C::ProvideDelegate => self.provide_delegate(),
            C::Invoke => self.member_or_extension(),
            C::Contains => self
                .member_or_extension()
                .or_else(|| self.single_parameter())
                .or_else(|| self.plain_parameters())
                .or_else(|| self.returns(WellKnownType::KotlinBoolean, "must return 'Boolean'")),
            C::Iterator | C::Next => self.member_or_extension().or_else(|| self.no_parameters()),
            C::HasNext => self
                .member_or_extension()
                .or_else(|| self.no_parameters())
                .or_else(|| self.returns(WellKnownType::KotlinBoolean, "must return 'Boolean'")),
            C::CompareTo => self
                .member_or_extension()
                .or_else(|| self.returns(WellKnownType::KotlinInt, "must return 'Int'"))
                .or_else(|| self.single_parameter())
                .or_else(|| self.plain_parameters()),
            C::Plus
            | C::Minus
            | C::Times
            | C::Div
            | C::Rem
            | C::RangeTo
            | C::RangeUntil => self
                .member_or_extension()
                .or_else(|| self.single_parameter())
                .or_else(|| self.plain_parameters()),
            C::UnaryPlus | C::UnaryMinus | C::Not => {
                self.member_or_extension().or_else(|| self.no_parameters())
            }
            C::Inc | C::Dec => self.member_or_extension().or_else(|| self.step_result()),
            C::PlusAssign
            | C::MinusAssign
            | C::TimesAssign
            | C::DivAssign
            | C::RemAssign => self
                .member_or_extension()
                .or_else(|| self.returns(WellKnownType::KotlinUnit, "must return 'Unit'"))
                .or_else(|| self.single_parameter())
                .or_else(|| self.plain_parameters()),
        }
    }

    fn receiver_type_node(&self) -> Option<SyntaxNode> {
        self.node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_RECEIVER_TYPE)
            .and_then(|receiver| receiver.children().find(|c| is_type_node(c.kind())))
    }

    /// Whether the function is a member: its nearest enclosing body is a
    /// class's and not a block's.
    fn is_member(&self) -> bool {
        self.node
            .ancestors()
            .skip(1)
            .find_map(|ancestor| match ancestor.kind() {
                SyntaxKind::KT_CLASS_BODY => Some(true),
                SyntaxKind::KT_BLOCK | SyntaxKind::KT_LAMBDA_EXPR => Some(false),
                _ => None,
            })
            .unwrap_or(false)
    }

    fn member_or_extension(&self) -> Option<&'static str> {
        (self.receiver_type_node().is_none() && !self.is_member())
            .then_some("must be a member or an extension function")
    }

    fn no_parameters(&self) -> Option<&'static str> {
        (!self.params.is_empty()).then_some("must have no value parameters")
    }

    fn single_parameter(&self) -> Option<&'static str> {
        (self.params.len() != 1).then_some("must have a single value parameter")
    }

    /// No parameter has a default value or is `vararg`.
    fn plain_parameters(&self) -> Option<&'static str> {
        self.params.iter().find_map(|param| {
            if has_default(param) {
                Some("must not have parameters with default values")
            } else if has_modifier(param, "vararg") {
                Some("must not have varargs")
            } else {
                None
            }
        })
    }

    fn set_parameters(&self) -> Option<&'static str> {
        if self.params.len() < 2 {
            return Some("must have at least 2 value parameters");
        }
        self.params
            .last()
            .is_some_and(|last| has_default(last) || has_modifier(last, "vararg"))
            .then_some("last parameter must not have a default value or be a vararg")
    }

    fn delegate(&self, arity: usize, too_few: &'static str) -> Option<&'static str> {
        self.member_or_extension()
            .or_else(|| self.plain_parameters())
            .or_else(|| (self.params.len() < arity).then_some(too_few))
            .or_else(|| {
                (self.params.len() > arity
                    && self.feature("ForbidGetSetValueWithTooManyParameters"))
                .then_some(if arity == 2 {
                    "must have at most 2 value parameters"
                } else {
                    "must have at most 3 value parameters"
                })
            })
            .or_else(|| self.property_parameter())
            .or_else(|| self.not_suspend())
    }

    fn provide_delegate(&self) -> Option<&'static str> {
        self.member_or_extension()
            .or_else(|| self.plain_parameters())
            .or_else(|| (self.params.len() != 2).then_some("must have exactly 2 value parameters"))
            .or_else(|| self.property_parameter())
            .or_else(|| self.not_suspend())
    }

    fn not_suspend(&self) -> Option<&'static str> {
        has_modifier(self.node, "suspend").then_some("must not be suspend")
    }

    fn feature(&self, name: &str) -> bool {
        let db = self.cx.db();
        vlie_salsa::resolve_target_versions(db, self.cx.file().file_id(db))
            .kotlin_feature_enabled(name)
    }

    /// The second parameter takes a `KProperty<*>`.
    fn property_parameter(&self) -> Option<&'static str> {
        const REASON: &str = "second parameter must be of type KProperty<*> or its supertype";
        let db = self.cx.db();
        let node = self.params.get(1).and_then(type_child)?;
        match self.written(&node) {
            Read::Unknown => None,
            Read::Class { ty, .. } => {
                let TypeKind::Applied { base, .. } = ty.kind(db) else {
                    return Some(REASON);
                };
                let fqn = base.fqn(db);
                let supertype = match (fqn.package.as_str(), fqn.class_path.last()) {
                    ("kotlin.reflect", Some(name)) => match name.as_str() {
                        "KProperty" | "KCallable" => takes_star(&self.type_ref(&node)),
                        "KAnnotatedElement" => true,
                        _ => false,
                    },
                    ("kotlin", Some(name)) => name.as_str() == "Any",
                    ("java.lang", Some(name)) => name.as_str() == "Object",
                    _ => false,
                };
                (!supertype).then_some(REASON)
            }
            Read::Variable { .. } | Read::Function => Some(REASON),
        }
    }

    /// `equals` overrides the one of `Any`.
    fn equals(&self) -> Option<&'static str> {
        const REASON: &str = "must override 'equals()' in Any";
        if self.receiver_type_node().is_some() || !self.is_member() {
            return Some("must be a member function");
        }
        // A value class can declare a typed `equals` behind an experimental
        // feature.
        let class = self.node.ancestors().skip(1).find(|a| {
            matches!(
                a.kind(),
                SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL
            )
        });
        if class.is_some_and(|c| has_modifier(&c, "value")) {
            return None;
        }
        // Until language version 2.5 kotlinc only warns in an enum entry or
        // an object expression.
        let anonymous = self
            .node
            .ancestors()
            .skip(1)
            .find(|a| a.kind() == SyntaxKind::KT_CLASS_BODY)
            .and_then(|body| body.parent())
            .is_some_and(|owner| {
                matches!(
                    owner.kind(),
                    SyntaxKind::KT_ENUM_ENTRY | SyntaxKind::KT_OBJECT_LITERAL
                )
            });
        if anonymous && !self.feature("ForbidOperatorEqualsInEnumEntriesAndAnonymousObjects") {
            return None;
        }
        let [param] = &self.params[..] else {
            return Some(REASON);
        };
        let node = type_child(param)?;
        match self.written(&node) {
            Read::Unknown => None,
            Read::Class { ty, nullable } => {
                let any = matches!(ty.kind(self.cx.db()), TypeKind::Applied { base, .. }
                    if base.is(self.cx.db(), WellKnownType::KotlinAny));
                (!(any && nullable)).then_some(REASON)
            }
            Read::Variable { .. } | Read::Function => Some(REASON),
        }
    }

    fn returns(&self, class: WellKnownType, reason: &'static str) -> Option<&'static str> {
        (self.result().is(self.cx.db(), class) == Some(false)).then_some(reason)
    }

    /// What `inc` and `dec` return is a subtype of their receiver.
    fn step_result(&self) -> Option<&'static str> {
        const REASON: &str = "receiver must be a supertype of the return type";
        let db = self.cx.db();
        let receiver = match self.receiver_type_node() {
            Some(node) => self.written(&node),
            None => self.dispatch_receiver(),
        };
        let result = self.result();
        let fits = match (&receiver, &result) {
            (Read::Unknown | Read::Function, _) | (_, Read::Unknown | Read::Function) => true,
            (
                Read::Class {
                    nullable: false, ..
                },
                Read::Class { nullable: true, .. } | Read::Variable { nullable: true, .. },
            )
            | (
                Read::Variable {
                    nullable: false, ..
                },
                Read::Class { nullable: true, .. } | Read::Variable { nullable: true, .. },
            ) => false,
            (_, Read::Class { ty, .. }) if ty.is_nothing(db) => true,
            (Read::Class { ty: expected, .. }, Read::Class { ty: actual, .. }) => {
                SubtypeChecker::new(db, self.cx.view()).is_subtype(*actual, *expected)
            }
            (Read::Variable { .. }, Read::Class { .. }) => false,
            // A bound can make a type parameter a subtype of the receiver.
            (_, Read::Variable { .. }) => true,
        };
        (!fits).then_some(REASON)
    }

    /// The class whose member the function is, unknown for one a body
    /// declares.
    fn dispatch_receiver(&self) -> Read<'db> {
        let local = self.node.ancestors().any(|a| a.kind() == SyntaxKind::KT_BLOCK);
        match self.cx.class_at(&self.cx.import_map(), self.node) {
            Some(class) if !local => Read::Class {
                ty: self.class_type(class),
                nullable: false,
            },
            _ => Read::Unknown,
        }
    }

    fn class_type(&self, class: TypeId<'db>) -> Type<'db> {
        Type::new(
            self.cx.db(),
            TypeKind::Applied {
                base: class,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        )
    }

    /// The declared or inferred return type.
    fn result(&self) -> Read<'db> {
        let db = self.cx.db();
        let mut after_params = false;
        for child in self.node.children() {
            if child.kind() == SyntaxKind::KT_PARAM_LIST {
                after_params = true;
            } else if after_params && is_type_node(child.kind()) {
                return self.written(&child);
            }
        }
        let expression_body = self
            .node
            .children_with_tokens()
            .filter_map(|c| c.into_token())
            .any(|t| t.kind() == SyntaxKind::EQ);
        if !expression_body {
            return Read::Class {
                ty: Type::new(db, TypeKind::Unit, Nullability::NotNull),
                nullable: false,
            };
        }
        let Some(ty) = self.inferred_result() else {
            return Read::Unknown;
        };
        match ty.kind(db) {
            TypeKind::Error => Read::Unknown,
            TypeKind::Applied { .. }
            | TypeKind::Unit
            | TypeKind::Primitive(_)
            | TypeKind::Never => Read::Class {
                ty,
                nullable: ty.nullability(db) == Nullability::Nullable,
            },
            _ => Read::Unknown,
        }
    }

    fn inferred_result(&self) -> Option<Type<'db>> {
        let db = self.cx.db();
        let bodies = self.bodies.get_or_init(|| {
            self.cx
                .functions()
                .into_iter()
                .filter_map(|func| {
                    let node = vlie_hir::function_declaration_node(db, func)?;
                    Some((node.text_range(), func))
                })
                .collect()
        });
        vlie_infer::fn_inferred_return_type(db, *bodies.get(&self.node.text_range())?)
    }

    /// The type written at `node`, with a typealias expanded.
    fn type_ref(&self, node: &SyntaxNode) -> TypeRef {
        let db = self.cx.db();
        let written = vlie_def::kotlin_type_ref(node);
        let written = written.unannotated();
        vlie_def::expand_type_alias(db, self.cx.file().file_id(db), written)
            .unwrap_or_else(|| written.clone())
    }

    fn written(&self, node: &SyntaxNode) -> Read<'db> {
        match self.type_ref(node).unannotated() {
            TypeRef::Function { .. } => Read::Function,
            type_ref @ TypeRef::Named {
                qualifier,
                name,
                nullable,
                ..
            } => {
                let nullable = *nullable == Nullability::Nullable;
                // A type parameter shadows a class of its name.
                if qualifier.is_empty() && in_scope_type_param_names(node).contains(name.as_str())
                {
                    return Read::Variable {
                        nullable,
                    };
                }
                if let Some(class) = self.cx.resolve_type_ref_at(node, type_ref) {
                    let ty = self.class_type(class);
                    return Read::Class { ty, nullable };
                }
                Read::Unknown
            }
            _ => Read::Unknown,
        }
    }
}

/// Whether `KProperty<*>` passes for `type_ref`, a `KProperty` or a
/// `KCallable`: every argument takes any value.
fn takes_star(type_ref: &TypeRef) -> bool {
    let TypeRef::Named { type_args, .. } = type_ref.unannotated() else {
        return false;
    };
    type_args.iter().all(|arg| match arg.unannotated() {
        TypeRef::Wildcard { bound: None } => true,
        TypeRef::Named { name, nullable, .. } => {
            name.as_str() == "Any" && *nullable == Nullability::Nullable
        }
        _ => false,
    })
}

/// Whether `name` is a destructuring convention, `component` and a number.
fn is_component(name: &str) -> bool {
    name.strip_prefix("component")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn has_default(param: &SyntaxNode) -> bool {
    param
        .children_with_tokens()
        .filter_map(|c| c.into_token())
        .any(|t| t.kind() == SyntaxKind::EQ)
}

fn type_child(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.children().find(|c| is_type_node(c.kind()))
}

fn is_type_node(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_USER_TYPE | SyntaxKind::KT_NULLABLE_TYPE | SyntaxKind::KT_FUNCTION_TYPE
    )
}

/// The declared function name.
fn function_name(fun: &SyntaxNode) -> Option<SmolStr> {
    fun.children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME)
        .and_then(|n| {
            n.children_with_tokens()
                .filter_map(|c| c.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| SmolStr::new(vlie_parser::identifier_name(t.text())))
        })
}
