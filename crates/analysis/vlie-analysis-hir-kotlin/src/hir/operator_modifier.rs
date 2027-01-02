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
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::FunctionLoc;
use vlie_inference_bodies::SubtypeChecker;
use vlie_item_tree::{TypeRef, WildcardBound};
use vlie_name_resolution::ConventionName;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{DeclOrigin, TypeId, WellKnownType};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

use vlie_analysis_declarations_kotlin::semantic::modifiers::{has_modifier, modifier_range};
use vlie_analysis_declarations_kotlin::semantic::resolution::{
    in_scope_type_param_names, is_type_node,
};
use vlie_analysis_hir_context::HirFileCheck;
use vlie_analysis_semantic_context::semantic::SemanticContext;

/// The check that reports K18002 on each `operator` function whose
/// declaration isn't one its convention can call.
pub struct InapplicableOperatorModifier;

impl HirFileCheck for InapplicableOperatorModifier {
    fn name(&self) -> &'static str {
        "KotlinInapplicableOperatorModifier"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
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
            if !declaration.fits_convention(&name) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KInapplicableOperatorModifier,
                    modifier,
                    [name],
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

    /// Whether the convention `name` can call this declaration, by kotlinc's
    /// checks of that name.
    fn fits_convention(&self, name: &str) -> bool {
        use ConventionName as C;
        let Some(convention) = ConventionName::from_name(name) else {
            return if is_component(name) {
                self.is_member_or_extension() && self.params.is_empty()
            } else if name == "equals" {
                self.overrides_any_equals()
            } else {
                // `of` belongs to collection literals, an experimental
                // feature, which kotlinc reports as such. No other name has a
                // convention.
                name == "of"
            };
        };
        match convention {
            C::Mod | C::ModAssign => false,
            C::Get => self.is_member_or_extension() && !self.params.is_empty(),
            C::Set => self.is_member_or_extension() && self.takes_index_and_value(),
            C::GetValue => self.is_delegate_accessor(2),
            C::SetValue => self.is_delegate_accessor(3),
            C::ProvideDelegate => {
                self.is_member_or_extension()
                    && self.has_plain_parameters()
                    && self.params.len() == 2
                    && self.takes_property()
                    && !self.is_suspend()
            }
            C::Invoke => self.is_member_or_extension(),
            C::Contains => {
                self.is_member_or_extension()
                    && self.takes_one_plain_parameter()
                    && self.can_return(WellKnownType::KotlinBoolean)
            }
            C::Iterator | C::Next | C::UnaryPlus | C::UnaryMinus | C::Not => {
                self.is_member_or_extension() && self.params.is_empty()
            }
            C::HasNext => {
                self.is_member_or_extension()
                    && self.params.is_empty()
                    && self.can_return(WellKnownType::KotlinBoolean)
            }
            C::CompareTo => {
                self.is_member_or_extension()
                    && self.takes_one_plain_parameter()
                    && self.can_return(WellKnownType::KotlinInt)
            }
            C::Plus | C::Minus | C::Times | C::Div | C::Rem | C::RangeTo | C::RangeUntil => {
                self.is_member_or_extension() && self.takes_one_plain_parameter()
            }
            C::Inc | C::Dec => self.is_member_or_extension() && self.returns_receiver_subtype(),
            C::PlusAssign | C::MinusAssign | C::TimesAssign | C::DivAssign | C::RemAssign => {
                self.is_member_or_extension()
                    && self.takes_one_plain_parameter()
                    && self.can_return(WellKnownType::KotlinUnit)
            }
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

    /// Whether the class body around the function is that of an enum entry or
    /// an object expression, whose class has no name.
    fn class_is_unnamed(&self) -> bool {
        self.node
            .ancestors()
            .skip(1)
            .find(|a| a.kind() == SyntaxKind::KT_CLASS_BODY)
            .and_then(|body| body.parent())
            .is_some_and(|owner| {
                matches!(
                    owner.kind(),
                    SyntaxKind::KT_ENUM_ENTRY | SyntaxKind::KT_OBJECT_LITERAL
                )
            })
    }

    fn is_member_or_extension(&self) -> bool {
        self.receiver_type_node().is_some() || self.is_member()
    }

    fn takes_one_plain_parameter(&self) -> bool {
        self.params.len() == 1 && self.has_plain_parameters()
    }

    /// Whether no parameter has a default value or is `vararg`.
    fn has_plain_parameters(&self) -> bool {
        self.params.iter().all(is_plain)
    }

    /// Whether the parameters are those of `set`: an index at least, and a
    /// plain value last.
    fn takes_index_and_value(&self) -> bool {
        self.params.len() >= 2 && self.params.last().is_some_and(is_plain)
    }

    /// Whether this can be the `getValue` or `setValue` of a delegate, which
    /// take `arity` parameters.
    fn is_delegate_accessor(&self, arity: usize) -> bool {
        self.is_member_or_extension()
            && self.has_plain_parameters()
            && self.params.len() >= arity
            && (self.params.len() == arity
                || !self.feature("ForbidGetSetValueWithTooManyParameters"))
            && self.takes_property()
            && !self.is_suspend()
    }

    fn is_suspend(&self) -> bool {
        has_modifier(self.node, "suspend")
    }

    fn feature(&self, name: &str) -> bool {
        let db = self.cx.db();
        vlie_salsa::resolve_target_versions(db, self.cx.file().file_id(db))
            .kotlin_feature_enabled(name)
    }

    /// Whether the second parameter takes a `KProperty<*>`, or its type isn't
    /// known.
    fn takes_property(&self) -> bool {
        let db = self.cx.db();
        let Some(node) = self.params.get(1).and_then(type_child) else {
            return true;
        };
        match self.written(&node) {
            Read::Unknown => true,
            Read::Class { ty, .. } => {
                let TypeKind::Applied { base, .. } = ty.kind(db) else {
                    return false;
                };
                let fqn = base.fqn(db);
                match (fqn.package.as_str(), fqn.class_path.as_ref()) {
                    ("kotlin.reflect", [name]) => match name.as_str() {
                        "KProperty" | "KCallable" => {
                            takes_star(self.cx, &node, &self.type_ref(&node))
                        }
                        "KAnnotatedElement" => true,
                        _ => false,
                    },
                    ("kotlin", [name]) => name.as_str() == "Any",
                    ("java.lang", [name]) => name.as_str() == "Object",
                    _ => false,
                }
            }
            Read::Variable { .. } | Read::Function => false,
        }
    }

    /// Whether this is an `equals` that overrides the one of `Any`.
    fn overrides_any_equals(&self) -> bool {
        if self.receiver_type_node().is_some() || !self.is_member() {
            return false;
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
            return true;
        }
        // Until language version 2.5 kotlinc only warns in a class without a
        // name.
        if self.class_is_unnamed()
            && !self.feature("ForbidOperatorEqualsInEnumEntriesAndAnonymousObjects")
        {
            return true;
        }
        let [param] = &self.params[..] else {
            return false;
        };
        let Some(node) = type_child(param) else {
            return true;
        };
        match self.written(&node) {
            Read::Unknown => true,
            Read::Class { ty, nullable } => {
                let any = matches!(ty.kind(self.cx.db()), TypeKind::Applied { base, .. }
                    if base.is(self.cx.db(), WellKnownType::KotlinAny));
                any && nullable
            }
            Read::Variable { .. } | Read::Function => false,
        }
    }

    /// Whether the function returns `class`, or its return type isn't known.
    fn can_return(&self, class: WellKnownType) -> bool {
        self.result().is(self.cx.db(), class) != Some(false)
    }

    /// Whether what `inc` or `dec` returns is a subtype of its receiver, or
    /// one of the two types isn't known.
    fn returns_receiver_subtype(&self) -> bool {
        let db = self.cx.db();
        let result = self.result();
        let receiver = match self.receiver_type_node() {
            Some(node) => self.written(&node),
            None if self.class_is_unnamed() => return self.can_return_unnamed(&result),
            None => self.dispatch_receiver(),
        };
        match (&receiver, &result) {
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
        }
    }

    /// Whether `result` may be a subtype of the class without a name around
    /// the function. No written type but `Nothing` is, and an inferred one is
    /// when it comes from `this`, which in an enum entry has the type of the
    /// enum class.
    fn can_return_unnamed(&self, result: &Read<'db>) -> bool {
        let db = self.cx.db();
        let Read::Class { ty, nullable } = result else {
            return true;
        };
        if *nullable || ty.is_nothing(db) {
            return !nullable;
        }
        let TypeKind::Applied { base, .. } = ty.kind(db) else {
            return false;
        };
        self.result_type_node().is_none()
            && (matches!(base.origin(db), DeclOrigin::Anonymous { .. })
                || self.cx.class_at(&self.cx.import_map(), self.node) == Some(*base))
    }

    /// The class whose member the function is, unknown for one a body or an
    /// object expression declares.
    fn dispatch_receiver(&self) -> Read<'db> {
        let local = self.node.ancestors().any(|a| {
            matches!(
                a.kind(),
                SyntaxKind::KT_BLOCK | SyntaxKind::KT_LAMBDA_EXPR | SyntaxKind::KT_OBJECT_LITERAL
            )
        });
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

    /// The return type the function writes after its parameters.
    fn result_type_node(&self) -> Option<SyntaxNode> {
        self.node
            .children()
            .skip_while(|child| child.kind() != SyntaxKind::KT_PARAM_LIST)
            .find(|child| is_type_node(child.kind()))
    }

    /// The declared or inferred return type.
    fn result(&self) -> Read<'db> {
        let db = self.cx.db();
        if let Some(node) = self.result_type_node() {
            return self.written(&node);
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
                    let node = vlie_hir_queries::function_declaration_node(db, func)?;
                    Some((node.text_range(), func))
                })
                .collect()
        });
        vlie_inference_bodies::fn_inferred_return_type(db, *bodies.get(&self.node.text_range())?)
    }

    /// The type written at `node`, with a typealias expanded.
    fn type_ref(&self, node: &SyntaxNode) -> TypeRef {
        let db = self.cx.db();
        let written = vlie_item_tree::kotlin_type_ref(node);
        let written = written.unannotated();
        vlie_declarations_kotlin::expand_type_alias(db, self.cx.file().file_id(db), written)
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
                if qualifier.is_empty() && in_scope_type_param_names(node).contains(name.as_str()) {
                    return Read::Variable { nullable };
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
/// `KCallable`: every argument takes any value, as `*`, `Any?` and
/// `out Any?` do.
fn takes_star(cx: &SemanticContext<'_>, node: &SyntaxNode, type_ref: &TypeRef) -> bool {
    let TypeRef::Named { type_args, .. } = type_ref.unannotated() else {
        return false;
    };
    let is_any = |ty: &TypeRef| {
        let db = cx.db();
        if !cx
            .resolve_type_ref_at(node, ty)
            .is_some_and(|class| class.is(db, WellKnownType::KotlinAny))
        {
            return false;
        }
        let nullable = |ty: &TypeRef| {
            matches!(ty.unannotated(), TypeRef::Named { nullable, .. }
                if *nullable == Nullability::Nullable)
        };
        if nullable(ty) {
            return true;
        }
        let file = cx.file().file_id(db);
        let enclosing = cx
            .class_at(&cx.import_map(), node)
            .map_or_else(Vec::new, |class| {
                vlie_declarations_kotlin::class_and_enclosing(db, class)
            });
        vlie_declarations_kotlin::type_alias_in_scope(db, file, &enclosing, ty)
            .and_then(|alias| vlie_declarations_kotlin::expand_type_alias_loc(db, file, alias, ty))
            .is_some_and(|expanded| nullable(&expanded))
    };
    type_args.iter().all(|arg| match arg.unannotated() {
        TypeRef::Wildcard { bound: None } => true,
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, bound)),
        } => is_any(bound),
        other => is_any(other),
    })
}

/// Whether `name` is a destructuring convention, `component` and a number.
fn is_component(name: &str) -> bool {
    name.strip_prefix("component")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether `param` has no default value and isn't `vararg`.
fn is_plain(param: &SyntaxNode) -> bool {
    !has_default(param) && !has_modifier(param, "vararg")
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

/// The declared function name.
fn function_name(fun: &SyntaxNode) -> Option<SmolStr> {
    fun.children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME)
        .and_then(|n| {
            n.children_with_tokens()
                .filter_map(|c| c.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| SmolStr::new(vlie_parse_queries::identifier_name(t.text())))
        })
}
