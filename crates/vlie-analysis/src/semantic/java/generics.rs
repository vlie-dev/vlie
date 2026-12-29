// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Generics & type-argument semantic checks (theme `EJ09`).
//!
//! These run over the resolved model: unlike the syntax analysis they may resolve
//! a type reference to its declaration and compare the supplied type-argument
//! count against the declaration's type-parameter count. Ranges come from the
//! CST (`cx.cst_root()`) since the diet item tree does not carry them.

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::{ClassItem, MemberItem, Modifiers, Name, TypeRef};
use vlie_infer::{SubtypeChecker, parameterized_supertypes};
use vlie_parser::SyntaxNode;
use vlie_salsa::{TypeId, WellKnownType};
use vlie_types::{Nullability, Type, TypeKind};

use crate::semantic::common::{class_item_of, ident_text, significant_text};
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// J09004 / J09005 — a parameterized type reference whose type-argument count
/// does not match the declaration's type-parameter count.
///
/// - zero declared parameters + explicit arguments → J09005 TypeDoesNotTakeParameters
/// - otherwise a count mismatch → J09004 WrongNumberOfTypeArguments
///
/// A raw use (no type arguments) and the diamond form are always legal and are
/// skipped, as is any reference whose base does not resolve from source (a type
/// variable, an unresolved type — nothing to compare against).
pub struct GenericsArityCheck;

impl SemanticCheck for GenericsArityCheck {
    fn name(&self) -> &'static str {
        "GenericsArityCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::TypeDoesNotTakeParameters,
            DiagnosticKind::WrongNumberOfTypeArguments,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(GenericsArityVisitor)
    }
}

struct GenericsArityVisitor;

impl SemanticVisitor for GenericsArityVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_TYPE]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // Count the supplied type arguments straight from the CST — this is the
        // reliable source for arity (the item-tree `TypeRef` loses
        // `TYPE_ARG`-wrapped arguments).
        let supplied = count_type_args(node);
        // Raw use / diamond: no arguments to check.
        if supplied == 0 {
            return;
        }
        let type_ref = vlie_def::java_type_ref(node);
        let TypeRef::Named { name, .. } = type_ref.unannotated() else {
            return;
        };
        // A member type of an enclosing class shadows a top-level one of the
        // same name (JLS 6.4.1), so the name resolves in the class scope.
        let Some(tid) = cx.resolve_type_ref_at(node, &type_ref) else {
            return;
        };
        let declared = vlie_hir::class_type_params(cx.db(), cx.view(), tid).len();
        if supplied == declared {
            return;
        }
        let (kind, args): (DiagnosticKind, Vec<SmolStr>) = if declared == 0 {
            (
                DiagnosticKind::TypeDoesNotTakeParameters,
                vec![SmolStr::new(name.as_str())],
            )
        } else {
            (
                DiagnosticKind::WrongNumberOfTypeArguments,
                vec![
                    SmolStr::new(name.as_str()),
                    SmolStr::new(declared.to_string()),
                ],
            )
        };
        out.push(Diagnostic::with_args(kind, node.text_range(), args));
    }
}

/// J09009 — a type parameter whose **first** bound is itself a type variable,
/// followed by additional bounds (`<T extends V & Comparable<T>>`). JLS §4.4
/// requires a type-variable bound to be the sole bound. Pure structural /
/// name-based: the first bound names one of the sibling type parameters.
pub struct MalformedBoundsCheck;

impl SemanticCheck for MalformedBoundsCheck {
    fn name(&self) -> &'static str {
        "MalformedBoundsCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::MalformedTypeParameterBounds]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(MalformedBoundsVisitor)
    }
}

struct MalformedBoundsVisitor;

impl SemanticVisitor for MalformedBoundsVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::TYPE_PARAM_LIST]
    }

    fn visit(&mut self, list: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // Type variables in scope for this list's bounds: its own parameters
        // plus every enclosing list's (a method bound may reference a class
        // type parameter — `class C<X> { <Y extends X & I> ... }`).
        let names: rustc_hash::FxHashSet<String> = std::iter::once(list.clone())
            .chain(
                // Each enclosing declaration's own type-param list (its direct
                // child), so a method bound sees the class's type variables.
                list.ancestors().filter_map(|anc| {
                    anc.children()
                        .find(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
                }),
            )
            .flat_map(|l| {
                l.children()
                    .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM)
                    .filter_map(|tp| type_param_name(&tp))
                    .collect::<Vec<_>>()
            })
            .collect();

        for tp in list
            .children()
            .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM)
        {
            let Some(bound) = tp.children().find(|c| c.kind() == SyntaxKind::TYPE_BOUND) else {
                continue;
            };
            let bounds: Vec<_> = bound
                .children()
                .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE)
                .collect();
            // Only a first bound that is itself a type variable, with at least
            // one more bound after it, is illegal.
            if bounds.len() < 2 {
                continue;
            }
            let Some(first_name) = class_type_simple_name(&bounds[0]) else {
                continue;
            };
            // The bounds from the type variable through the last, as javac
            // reports at the bound that follows the variable (ADR-0531).
            if names.contains(&first_name) {
                let last = bounds
                    .last()
                    .map_or(bounds[0].text_range(), |b| b.text_range());
                out.push(Diagnostic::with_args(
                    DiagnosticKind::MalformedTypeParameterBounds,
                    rowan::TextRange::new(bounds[0].text_range().start(), last.end()),
                    [SmolStr::new(&first_name)],
                ));
            }
        }
    }
}

/// J09006 — array creation whose element type is generic (`new Box<String>[5]`)
/// or a type variable (`new E[3]`). Neither is reifiable, so the JVM cannot
/// allocate the array. Purely structural: a `TYPE_ARG_LIST` on the element, or
/// an element name that is a type variable in scope.
pub struct GenericArrayCreationCheck;

impl SemanticCheck for GenericArrayCreationCheck {
    fn name(&self) -> &'static str {
        "GenericArrayCreationCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::GenericArrayCreation]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(GenericArrayCreationVisitor)
    }
}

struct GenericArrayCreationVisitor;

impl SemanticVisitor for GenericArrayCreationVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::NEW_ARRAY_EXPR]
    }

    fn visit(
        &mut self,
        new_arr: &SyntaxNode,
        _cx: &SemanticContext<'_>,
        out: &mut Vec<Diagnostic>,
    ) {
        let Some(elem) = new_arr
            .children()
            .find(|c| c.kind() == SyntaxKind::CLASS_TYPE)
        else {
            return;
        };
        // JLS §4.7: a parameterized type is reifiable (so an array of it is
        // legal) when every type argument is an *unbounded* wildcard —
        // `new Class<?>[n]` erases unambiguously, unlike `new List<String>[n]`
        // or `new List<? extends Number>[n]`.
        // javac gives a diamond's class its own type parameters, so an array
        // of it is generic too.
        let is_diamond = elem
            .children()
            .any(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST && c.children().next().is_none());
        let is_generic =
            is_diamond || count_type_args(&elem) > 0 && !all_type_args_unbounded_wildcards(&elem);
        let is_type_var = !is_generic
            && class_type_simple_name(&elem)
                .is_some_and(|n| enclosing_type_var_names(new_arr).contains(&n));
        if is_generic || is_type_var {
            out.push(Diagnostic::new(
                DiagnosticKind::GenericArrayCreation,
                new_arr.text_range(),
            ));
        }
    }
}

/// The errors of explicit constructor type arguments and of an anonymous
/// class's arguments that javac checks on the creation's form: type
/// arguments on an array creation, `new <A> T[n]` (J09019, JLS 15.10.1); on
/// an anonymous class of an interface, `new <A> I() {}` (J09018), or with
/// arguments, `new I(x) {}` (J11010), whose implicit constructor takes
/// neither (JLS 15.9.5.1); and with a diamond, `new <A> T<>()` (J10001, JLS
/// 15.9).
pub struct CreationFormCheck;

impl SemanticCheck for CreationFormCheck {
    fn name(&self) -> &'static str {
        "CreationFormCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::CannotCreateArrayWithTypeArguments,
            DiagnosticKind::AnonymousInterfaceWithTypeArguments,
            DiagnosticKind::AnonymousInterfaceWithArguments,
            DiagnosticKind::DiamondInferenceFailure,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(CreationFormVisitor::default())
    }
}

#[derive(Default)]
struct CreationFormVisitor {
    /// Each anonymous class of the file by its position, and whether the
    /// type its creation names, as inference resolved it in the creating
    /// body's scope, is an interface; read once, on the first creation
    /// with a class body.
    interface_bases: Option<Vec<(rowan::TextRange, bool)>>,
}

impl SemanticVisitor for CreationFormVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::NEW_EXPR, SyntaxKind::NEW_ARRAY_EXPR]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // Constructor type arguments sit between `new` and the type.
        let type_args = node
            .children()
            .find(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST);
        if node.kind() == SyntaxKind::NEW_ARRAY_EXPR {
            if let Some(type_args) = type_args {
                out.push(Diagnostic::new(
                    DiagnosticKind::CannotCreateArrayWithTypeArguments,
                    type_args.text_range(),
                ));
            }
            return;
        }
        let Some(type_node) = node.children().find(|c| c.kind() == SyntaxKind::CLASS_TYPE) else {
            return;
        };
        let diamond = count_type_args(&type_node) == 0
            && type_node
                .children()
                .any(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST);
        if type_args.is_some() && diamond {
            out.push(Diagnostic::new(
                DiagnosticKind::DiamondInferenceFailure,
                type_node.text_range(),
            ));
            return;
        }
        if !node.children().any(|c| c.kind() == SyntaxKind::CLASS_BODY) {
            return;
        }
        // The name is read in the creating body's scope, where a member type
        // the enclosing anonymous or local class inherits shadows an import
        // (JLS 6.4.1): inference resolved it there as the class's supertype.
        let Some(at) = super::inheritance::anonymous_class_position(node) else {
            return;
        };
        let bases = self.interface_bases.get_or_insert_with(|| {
            let db = cx.db();
            super::inheritance::anonymous_classes(cx)
                .into_iter()
                .map(|anonymous| {
                    let interface = vlie_infer::direct_supertypes(db, cx.view(), anonymous.class)
                        .into_iter()
                        .any(|s| cx.type_decl(s).kind(db).is_interface_like());
                    (anonymous.at, interface)
                })
                .collect()
        });
        if !bases
            .iter()
            .any(|&(base_at, interface)| base_at == at && interface)
        {
            return;
        }
        if let Some(type_args) = type_args {
            out.push(Diagnostic::new(
                DiagnosticKind::AnonymousInterfaceWithTypeArguments,
                type_args.text_range(),
            ));
        }
        if let Some(first_arg) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::ARG_LIST)
            .and_then(|args| args.children().next())
        {
            out.push(Diagnostic::new(
                DiagnosticKind::AnonymousInterfaceWithArguments,
                first_arg.text_range(),
            ));
        }
    }
}

/// J09001 — a member selected from a type variable (`T.class`, `T.field`,
/// `T.method()`, `T.Member`) that no bound of the variable has. javac selects
/// a member through the variable's bounds (JLS §4.9, §15.11), so a non-private
/// field, method or member type a bound declares or inherits is no selection from
/// the variable; `vlie-infer` resolves its qualifier to that bound and checks
/// it as the bound's own member. A class literal `T.class` has no class to
/// select from, since a type variable is erased at runtime. The qualifier of
/// a selection is a bare name that is a type variable in scope. A type
/// selected from one, `T.Member`, is reported only in the `extends` or
/// `implements` clause of the class declaring `T`, where javac attributes the
/// supertypes before `T` has a bound to read the member from.
pub struct SelectFromTypeVarCheck;

impl SemanticCheck for SelectFromTypeVarCheck {
    fn name(&self) -> &'static str {
        "SelectFromTypeVarCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::CannotSelectFromTypeVariable]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(SelectFromTypeVarVisitor)
    }
}

struct SelectFromTypeVarVisitor;

impl SemanticVisitor for SelectFromTypeVarVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        // `T.field` / `T.method()` are FIELD_ACCESS_EXPR (a method call nests the
        // access inside a CALL_EXPR); `T.class` is CLASS_LITERAL_EXPR.
        // A type selected from one, `Base<T.Inner>`, is a CLASS_TYPE whose
        // first name segment is the type variable.
        &[
            SyntaxKind::FIELD_ACCESS_EXPR,
            SyntaxKind::CLASS_LITERAL_EXPR,
            SyntaxKind::CLASS_TYPE,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if node.kind() == SyntaxKind::CLASS_TYPE {
            let segments: Vec<SyntaxNode> = node
                .children()
                .filter(|c| c.kind() == SyntaxKind::NAME_REF)
                .collect();
            // Anywhere else javac reads `T.Member` through `T`'s bounds, and a
            // member they lack is a type that resolves to nothing (J06007).
            if let [first, selected, ..] = segments.as_slice()
                && let Some(name) = ident_text(first)
                && in_own_supertype_clause(node, &name)
            {
                // The selection `T.Member`, whose `.` javac reports at.
                out.push(Diagnostic::with_args(
                    DiagnosticKind::CannotSelectFromTypeVariable,
                    rowan::TextRange::new(first.text_range().start(), selected.text_range().end()),
                    [SmolStr::new(&name)],
                ));
            }
            return;
        }
        // The qualifier is the selection's first child node; only a bare name can
        // be a type variable.
        let Some(qualifier) = node.children().next() else {
            return;
        };
        if qualifier.kind() != SyntaxKind::NAME_EXPR {
            return;
        }
        // The bare name lives at `NAME_EXPR > NAME_REF > IDENT`, a grandchild —
        // reach it via a descendant-token search rather than `ident_text`.
        let Some(name) = qualifier
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.kind() == SyntaxKind::IDENT)
            .map(|t| t.text().to_string())
        else {
            return;
        };
        // The selection `T.class` or `T.field`, whose `.` javac reports at
        // (ADR-0531).
        if enclosing_type_var_names(node).contains(&name) && !selects_bound_member(node, &name, cx)
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::CannotSelectFromTypeVariable,
                node.text_range(),
                [SmolStr::new(&name)],
            ));
        }
    }
}

/// Whether the selection `node`, `T.name` or the callee of `T.name(..)`, names
/// a method, or a field or member type, that a bound of the type variable `T`
/// declares or inherits. javac reads the member through the bounds (`Attr.selectSym`) and
/// reports `type.var.cant.be.deref` only when none has it; a class literal
/// `T.class` is no such member.
fn selects_bound_member(node: &SyntaxNode, var: &str, cx: &SemanticContext<'_>) -> bool {
    if node.kind() != SyntaxKind::FIELD_ACCESS_EXPR {
        return false;
    }
    let Some(member) = node
        .children_with_tokens()
        .skip_while(|e| e.kind() != SyntaxKind::DOT)
        .skip(1)
        .find_map(|e| match e {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
                Some(t.text().to_string())
            }
            rowan::NodeOrToken::Node(n) => ident_text(&n),
            rowan::NodeOrToken::Token(_) => None,
        })
    else {
        return false;
    };
    let invoked = node.parent().is_some_and(|parent| {
        parent.kind() == SyntaxKind::CALL_EXPR && parent.children().next().as_ref() == Some(node)
    });
    let member_use = if invoked {
        vlie_resolve::MemberUse::Invocation
    } else {
        vlie_resolve::MemberUse::Access
    };
    let import_map = cx.import_map();
    let crate::semantic::TypeNameAt::TypeVar(type_var) =
        crate::semantic::type_name_at(cx.db(), &import_map, node, var)
    else {
        return false;
    };
    vlie_resolve::type_var_offers_member(
        cx.db(),
        &import_map,
        &type_var.class_path,
        &type_var.method_params,
        &type_var.bounds,
        &member,
        member_use,
    )
}

/// The type references whose form only a reference type of a class or
/// interface can take: a primitive type argument, `List<int>` (J08030, JLS
/// 4.5.1), and type arguments on a type variable, `T<Integer>` (J08031, JLS
/// 4.5).
pub struct TypeFormCheck;

impl SemanticCheck for TypeFormCheck {
    fn name(&self) -> &'static str {
        "TypeFormCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::PrimitiveTypeArgument,
            DiagnosticKind::TypeVariableWithTypeArguments,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(TypeFormVisitor)
    }
}

struct TypeFormVisitor;

impl SemanticVisitor for TypeFormVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::PRIMITIVE_TYPE, SyntaxKind::CLASS_TYPE]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if node.kind() == SyntaxKind::PRIMITIVE_TYPE {
            let argument = node.parent().is_some_and(|p| {
                matches!(
                    p.kind(),
                    SyntaxKind::TYPE_ARG | SyntaxKind::TYPE_ARG_LIST | SyntaxKind::WILDCARD_TYPE
                )
            });
            if argument {
                // The type argument, a wildcard whose bound is primitive
                // included, as javac reports it at the `?` (ADR-0531).
                let range = node
                    .parent()
                    .filter(|p| p.kind() == SyntaxKind::WILDCARD_TYPE)
                    .map_or_else(|| node.text_range(), |wildcard| wildcard.text_range());
                out.push(Diagnostic::with_args(
                    DiagnosticKind::PrimitiveTypeArgument,
                    range,
                    [SmolStr::new(significant_text(node))],
                ));
            }
            return;
        }
        let segments: Vec<SyntaxNode> = node
            .children()
            .filter(|c| c.kind() == SyntaxKind::NAME_REF)
            .collect();
        let Some(first) = segments.first() else {
            return;
        };
        let Some(name) = ident_text(first) else {
            return;
        };
        if segments.len() == 1
            && count_type_args(node) > 0
            && enclosing_type_var_names(node).contains(&name)
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::TypeVariableWithTypeArguments,
                node.text_range(),
                [SmolStr::new(&name)],
            ));
        }
    }
}

/// J09007 — a generic class whose supertype chain reaches `java.lang.Throwable`.
/// The JVM cannot type-check `catch` against an erased parameterized exception,
/// so the language forbids it (JLS §8.1.2). Detection resolves the superclass and
/// walks its transitive supertypes for `java.lang.Throwable`.
pub struct GenericThrowableCheck;

impl SemanticCheck for GenericThrowableCheck {
    fn name(&self) -> &'static str {
        "GenericThrowableCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::GenericThrowable]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(GenericThrowableVisitor)
    }
}

struct GenericThrowableVisitor;

impl SemanticVisitor for GenericThrowableVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // Only a class that declares type parameters can be a *generic* throwable.
        let is_generic = node
            .children()
            .find(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
            .is_some_and(|l| l.children().any(|c| c.kind() == SyntaxKind::TYPE_PARAM));
        if !is_generic {
            return;
        }
        // The declared superclass (a class can only reach Throwable via `extends`).
        let Some(class_type) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::SUPER_CLASS)
            .and_then(|sc| sc.children().find(|c| c.kind() == SyntaxKind::CLASS_TYPE))
        else {
            return;
        };
        let type_ref = vlie_def::java_type_ref(&class_type);
        let Some(tid) = cx.resolve_type_ref_at(&class_type, &type_ref) else {
            return;
        };
        if extends_throwable(cx.db(), cx.view(), tid) {
            out.push(Diagnostic::new(
                DiagnosticKind::GenericThrowable,
                class_type.text_range(),
            ));
        }
    }
}

/// Whether `tid` is `java.lang.Throwable` or has it in its transitive supertype
/// chain.
fn extends_throwable<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> bool {
    if tid.is(db, WellKnownType::JavaLangThrowable) {
        return true;
    }
    let ty = Type::new(
        db,
        TypeKind::Applied {
            base: tid,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    parameterized_supertypes(db, view, ty).iter().any(|sup| {
        matches!(sup.kind(db), TypeKind::Applied { base, .. } if base.is(db, WellKnownType::JavaLangThrowable))
    })
}

/// J09002 / J09008 — a nested-type reference whose outer/inner parameterization
/// is malformed:
///
/// - `Outer<Args>.S` where `S` is a **static** nested type → J09002
///   StaticClassFromParameterizedType (a static member does not depend on the
///   outer's type arguments, so parameterizing the outer is meaningless).
/// - `Outer.Inner<Args>` where `Outer` is a **generic** type used raw and
///   `Inner` is a **non-static** inner type → J09008 ImproperlyFormedType (a
///   member of a raw type cannot carry type arguments).
///
/// Nested source types are not in the workspace type index, so static-ness is
/// read from the outer type's item tree rather than by resolving the member.
pub struct NestedTypeSelectionCheck;

impl SemanticCheck for NestedTypeSelectionCheck {
    fn name(&self) -> &'static str {
        "NestedTypeSelectionCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::StaticClassFromParameterizedType,
            DiagnosticKind::ImproperlyFormedType,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(NestedTypeSelectionVisitor)
    }
}

struct NestedTypeSelectionVisitor;

impl SemanticVisitor for NestedTypeSelectionVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_TYPE]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // The name segments and argument lists of this type reference, in order.
        let seq: Vec<SyntaxNode> = node
            .children()
            .filter(|c| matches!(c.kind(), SyntaxKind::NAME_REF | SyntaxKind::TYPE_ARG_LIST))
            .collect();
        let name_positions: Vec<usize> = seq
            .iter()
            .enumerate()
            .filter(|(_, n)| n.kind() == SyntaxKind::NAME_REF)
            .map(|(i, _)| i)
            .collect();
        // A nested selection needs at least two name segments (`Outer.Member`).
        let [outer_idx, .., member_idx] = name_positions[..] else {
            return;
        };
        let args_on_outer = seq
            .iter()
            .enumerate()
            .any(|(i, n)| n.kind() == SyntaxKind::TYPE_ARG_LIST && i < member_idx);
        let args_on_member = seq
            .iter()
            .enumerate()
            .any(|(i, n)| n.kind() == SyntaxKind::TYPE_ARG_LIST && i > member_idx);
        let (Some(outer_name), Some(member_name)) =
            (ident_text(&seq[outer_idx]), ident_text(&seq[member_idx]))
        else {
            return;
        };

        let outer_ref = TypeRef::named([], Name::new(outer_name.as_str()));
        let Some(outer_tid) = cx.resolve_type_ref_at(node, &outer_ref) else {
            return;
        };
        let Some(outer_item) = class_item_of(cx, outer_tid) else {
            return;
        };
        let Some((member_static, member_generic)) = nested_shape(&outer_item, &member_name) else {
            return;
        };

        if args_on_outer && member_static {
            out.push(Diagnostic::with_args(
                DiagnosticKind::StaticClassFromParameterizedType,
                node.text_range(),
                [SmolStr::new(&member_name)],
            ));
        } else if !args_on_outer
            && args_on_member
            && !member_static
            && !outer_item.type_params.is_empty()
        {
            out.push(Diagnostic::new(
                DiagnosticKind::ImproperlyFormedType,
                node.text_range(),
            ));
        } else if args_on_outer && !args_on_member && !member_static && member_generic {
            // `Outer<?>.Inner` parameterizes the outer type but leaves the
            // generic inner one raw, which no type can be (JLS 4.5).
            out.push(Diagnostic::new(
                DiagnosticKind::ImproperlyFormedType,
                node.text_range(),
            ));
        }
    }
}

/// J09003 — an explicit type argument that violates its type parameter's declared
/// bound (`Box<String>` for `class Box<T extends Number>`). Resolves each argument
/// and each bound to a type and checks assignability with the subtype checker.
pub struct TypeArgBoundsCheck;

impl SemanticCheck for TypeArgBoundsCheck {
    fn name(&self) -> &'static str {
        "TypeArgBoundsCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::TypeArgumentNotWithinBounds]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(TypeArgBoundsVisitor)
    }
}

struct TypeArgBoundsVisitor;

impl SemanticVisitor for TypeArgBoundsVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_TYPE]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let supplied = count_type_args(node);
        if supplied == 0 {
            return;
        }
        let type_ref = vlie_def::java_type_ref(node);
        if !matches!(type_ref.unannotated(), TypeRef::Named { .. }) {
            return;
        }
        let Some(tid) = cx.resolve_type_ref_at(node, &type_ref) else {
            return;
        };
        let Some(item) = class_item_of(cx, tid) else {
            return;
        };
        // A count mismatch is J09004/J09005's concern; only bound-check aligned
        // arguments.
        if item.type_params.len() != supplied {
            return;
        }
        let arg_nodes = type_arg_type_nodes(node);
        if arg_nodes.len() != supplied {
            return;
        }

        let mut checker = SubtypeChecker::new(cx.db(), cx.view());
        for (i, tp) in item.type_params.iter().enumerate() {
            // Flatten `T extends A & B` (stored as one `Intersection`) into
            // individual named bounds.
            let mut bound_refs: Vec<&TypeRef> = Vec::new();
            for b in tp.bounds.iter() {
                match b {
                    TypeRef::Intersection(inner) => bound_refs.extend(inner.iter()),
                    other => bound_refs.push(other),
                }
            }
            if bound_refs.is_empty() {
                continue;
            }
            let arg_ref = vlie_def::java_type_ref(&arg_nodes[i]);
            let TypeRef::Named { name: arg_name, .. } = arg_ref.unannotated() else {
                continue;
            };
            let Some(arg_tid) = cx.resolve_type_ref_at(&arg_nodes[i], &arg_ref) else {
                continue;
            };
            let arg_ty = applied(cx.db(), arg_tid);
            let bounds: Vec<(TypeId<'_>, Type<'_>)> = bound_refs
                .into_iter()
                .filter_map(|bound_ref| {
                    vlie_resolve::resolve_type_ref_in_class_in(cx.db(), cx.view(), tid, bound_ref)
                })
                .map(|bound_tid| (bound_tid, applied(cx.db(), bound_tid)))
                .collect();
            let bound_tys: Vec<Type<'_>> = bounds.iter().map(|(_, ty)| *ty).collect();
            // javac checks no argument against a bound it attributes as
            // erroneous.
            if vlie_infer::bound_is_erroneous(cx.db(), cx.view(), tid, &bound_tys) {
                continue;
            }
            for (bound_tid, bound_ty) in bounds {
                if !checker.is_subtype(arg_ty, bound_ty) {
                    let bound_name = bound_tid
                        .fqn(cx.db())
                        .class_path
                        .last()
                        .map(|s| s.as_str().to_string())
                        .unwrap_or_default();
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::TypeArgumentNotWithinBounds,
                        arg_nodes[i].text_range(),
                        [
                            SmolStr::new(arg_name.as_str()),
                            SmolStr::new(tp.name.as_str()),
                            SmolStr::new(&bound_name),
                        ],
                    ));
                    break;
                }
            }
        }
    }
}

/// A raw `Applied` type over `tid` with no arguments — enough for nominal
/// subtype checks against a declared bound.
fn applied<'db>(db: &'db dyn vlie_salsa::Db, tid: TypeId<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base: tid,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// Whether the outer class declares a nested type named `member`, and if so
/// whether it is static and whether it declares type parameters. `None` if no
/// such nested type is found.
///
/// The item tree already carries every implicit `static` a member type gets
/// (JLS §8.5.1/§8.9/§8.10.1 by its own kind, §9.5/§9.6 by its owner's), so
/// this reads the modifier rather than re-deriving the rule from the kinds.
fn nested_shape(outer: &ClassItem, member: &str) -> Option<(bool, bool)> {
    outer.members.iter().find_map(|m| match m {
        MemberItem::Nested(n) if n.name.as_ref().map(|nm| nm.as_str()) == Some(member) => Some((
            n.modifiers.contains(Modifiers::STATIC),
            !n.type_params.is_empty(),
        )),
        _ => None,
    })
}

/// The type node of each argument in a `CLASS_TYPE`'s `TYPE_ARG_LIST`, in order
/// (unwrapping the `TYPE_ARG` wrapper), for per-argument resolution and ranges.
fn type_arg_type_nodes(class_type: &SyntaxNode) -> Vec<SyntaxNode> {
    let Some(list) = type_args_on_last_segment(class_type) else {
        return Vec::new();
    };
    fn is_type_node(kind: SyntaxKind) -> bool {
        matches!(
            kind,
            SyntaxKind::CLASS_TYPE
                | SyntaxKind::PRIMITIVE_TYPE
                | SyntaxKind::ARRAY_TYPE
                | SyntaxKind::WILDCARD_TYPE
                | SyntaxKind::VAR_TYPE
        )
    }
    list.children()
        .filter_map(|c| match c.kind() {
            SyntaxKind::TYPE_ARG => c.children().find(|g| is_type_node(g.kind())),
            k if is_type_node(k) => Some(c),
            _ => None,
        })
        .collect()
}

/// The set of type-variable names in scope at `node` — the parameters of every
/// enclosing declaration's type-parameter list.
fn enclosing_type_var_names(node: &vlie_parser::SyntaxNode) -> rustc_hash::FxHashSet<String> {
    crate::semantic::type_param_owners(node)
        .filter_map(|(anc, _)| {
            anc.children()
                .find(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
        })
        .flat_map(|l| {
            l.children()
                .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM)
                .filter_map(|tp| type_param_name(&tp))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Whether `node` lies in the `extends` or `implements` clause of the class
/// or interface that declares the type variable `var`. javac attributes those
/// supertypes before the type variable has a bound, so `T.Member` there names
/// nothing to select from (`type.var.cant.be.deref`), whatever the bound
/// declares. The class's members are not yet in scope in its header (JLS
/// 6.3), so no member type of the name can shadow `var` there. A type
/// parameter's own bound, a member's signature and a nested class's header
/// all read `T` with its bound. A class's `extends` is its `SUPER_CLASS`,
/// an interface's its `EXTENDS_LIST`.
pub(crate) fn in_own_supertype_clause(node: &SyntaxNode, var: &str) -> bool {
    node.ancestors()
        .find(|a| {
            matches!(
                a.kind(),
                SyntaxKind::SUPER_CLASS | SyntaxKind::EXTENDS_LIST | SyntaxKind::IMPLEMENTS_LIST
            )
        })
        .and_then(|clause| clause.parent())
        .is_some_and(|decl| {
            decl.kind() != SyntaxKind::TYPE_PARAM
                && decl
                    .children()
                    .find(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
                    .is_some_and(|list| {
                        list.children()
                            .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM)
                            .filter_map(|tp| type_param_name(&tp))
                            .any(|name| name == var)
                    })
        })
}

/// The declared name of a `TYPE_PARAM` (its `NAME` child's identifier).
fn type_param_name(tp: &vlie_parser::SyntaxNode) -> Option<String> {
    tp.children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .and_then(|name| ident_text(&name))
}

/// The simple (unqualified) name of a `CLASS_TYPE` — the identifier of its last
/// `NAME_REF`, or a bare `IDENT` token.
fn class_type_simple_name(class_type: &vlie_parser::SyntaxNode) -> Option<String> {
    if let TypeRef::Named { name, .. } = vlie_def::java_type_ref(class_type).unannotated() {
        let s = name.as_str().to_string();
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

/// Count the type arguments in a `CLASS_TYPE`'s direct `TYPE_ARG_LIST`, robust
/// to both the `TYPE_ARG`-wrapped and bare-type-node CST shapes.
/// Whether every type argument of `class_type` is an unbounded wildcard
/// (`?`, not `? extends T` / `? super T`) — the JLS §4.7 condition for a
/// parameterized type to be reifiable.
fn all_type_args_unbounded_wildcards(class_type: &vlie_parser::SyntaxNode) -> bool {
    let Some(list) = class_type
        .children()
        .find(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
    else {
        return false;
    };
    let args: Vec<_> = list
        .children()
        .filter(|c| c.kind() == SyntaxKind::TYPE_ARG)
        .collect();
    !args.is_empty()
        && args.iter().all(|arg| {
            arg.children()
                .find(|c| c.kind() == SyntaxKind::WILDCARD_TYPE)
                .is_some_and(|w| w.children().next().is_none())
        })
}

/// The direct-child `TYPE_ARG_LIST` of a `CLASS_TYPE` that is attached to the
/// **referenced** segment — the last name segment, matching how
/// [`vlie_def::java_type_ref`] resolves `name`.
///
/// A qualified/nested reference like `Outer<Args>.Inner` stores every
/// segment's `NAME_REF` and `TYPE_ARG_LIST` as flat direct-child siblings of
/// the same `CLASS_TYPE` node (see `NestedTypeSelectionVisitor`'s `seq`
/// build), so blindly taking the *first* `TYPE_ARG_LIST` child grabs the
/// outer segment's arguments instead of the referenced type's own.
fn type_args_on_last_segment(class_type: &vlie_parser::SyntaxNode) -> Option<SyntaxNode> {
    let seq: Vec<SyntaxNode> = class_type
        .children()
        .filter(|c| matches!(c.kind(), SyntaxKind::NAME_REF | SyntaxKind::TYPE_ARG_LIST))
        .collect();
    let last_name_idx = seq.iter().rposition(|n| n.kind() == SyntaxKind::NAME_REF)?;
    seq[last_name_idx..]
        .iter()
        .find(|n| n.kind() == SyntaxKind::TYPE_ARG_LIST)
        .cloned()
}

fn count_type_args(class_type: &vlie_parser::SyntaxNode) -> usize {
    let Some(list) = type_args_on_last_segment(class_type) else {
        return 0;
    };
    list.children()
        .filter(|c| {
            matches!(
                c.kind(),
                SyntaxKind::TYPE_ARG
                    | SyntaxKind::CLASS_TYPE
                    | SyntaxKind::PRIMITIVE_TYPE
                    | SyntaxKind::ARRAY_TYPE
                    | SyntaxKind::WILDCARD_TYPE
                    | SyntaxKind::VAR_TYPE
            )
        })
        .count()
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;
    use crate::semantic::semantic_diagnostics;

    /// The diagnostics of a given kind emitted for a Java snippet, run through
    /// the full semantic stage (these checks are structural/from-source, so no
    /// classpath is required).
    fn diagnostics_of_kind(source: &str, kind: DiagnosticKind) -> Vec<Diagnostic> {
        let (mut db, sf) = TestDb::single_java(source);
        db.seal_workspace();
        semantic_diagnostics(db.db(), sf)
            .iter()
            .filter(|d| d.kind == kind)
            .cloned()
            .collect()
    }

    #[test]
    fn parameterized_outer_does_not_flag_arity_on_non_generic_inner() {
        // `Run<String>.RunExecution` — the type arguments belong to the
        // *outer* segment `Run`, not to `RunExecution` (which takes none).
        // `count_type_args`/`java_type_ref` must not misattribute them.
        assert!(
            diagnostics_of_kind(
                "class Run<X> { class RunExecution {} } \
                 class C { void f(Run<String>.RunExecution r) {} }",
                DiagnosticKind::TypeDoesNotTakeParameters,
            )
            .is_empty()
        );
    }

    #[test]
    fn non_generic_type_with_arguments_still_flagged() {
        // Regression guard: a plain (non-qualified) misuse must still fire.
        assert_eq!(
            diagnostics_of_kind(
                "class Plain {} class T { Plain<Integer> p; }",
                DiagnosticKind::TypeDoesNotTakeParameters,
            )
            .len(),
            1
        );
    }

    #[test]
    fn member_of_interface_is_implicitly_static() {
        // JLS §9.5: every member of an interface is implicitly `static`, so a
        // raw `Outer.Inner<Args>` reference is legal here even though `Inner`
        // is a plain (non-static-modifier) nested class.
        assert!(
            diagnostics_of_kind(
                "interface Outer<V> { class Inner<T> {} } \
                 class C { Outer.Inner<String> x; }",
                DiagnosticKind::ImproperlyFormedType,
            )
            .is_empty()
        );
    }

    #[test]
    fn member_of_raw_class_outer_still_flagged() {
        // Regression guard: the same shape with a `class` (not `interface`)
        // enclosing type must still fire — the member is genuinely non-static.
        assert_eq!(
            diagnostics_of_kind(
                "class Outer<T> { class Inner<U> {} } \
                 class C { Outer.Inner<String> bad; }",
                DiagnosticKind::ImproperlyFormedType,
            )
            .len(),
            1
        );
    }
}
