// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K14001 — KMultipleCompanionObjects
//! K14002 — KCompanionObjectInInvalidContext
//! K24001 — KInitBlockInInvalidContext
//! K14003 — KAbstractOrOpenModifierOnEnum
//! K14004 — KDataClassWithoutPrimaryConstructor
//!
//! The Kotlin parser always emits `KT_OBJECT_DECL` for both `object` and `companion object`
//! declarations. A companion object is identified by `companion` in its `KT_MODIFIER_LIST`.

mod data_class;
pub(super) use data_class::DataClassInvalidParameter;

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, SyntaxKind};

use crate::analysis::kotlin::is_interface;
use crate::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use crate::ast::kotlin::KtClassDecl;
use crate::parser::{AstNode, SyntaxNode};

/// Returns true if `node` is a companion object declaration.
/// The parser emits `KT_OBJECT_DECL` with `companion` in its `KT_MODIFIER_LIST`.
fn is_companion_object(node: &SyntaxNode) -> bool {
    if node.kind() != SyntaxKind::KT_OBJECT_DECL {
        return false;
    }
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .any(|ml| {
            ml.children_with_tokens().any(|e| {
                e.into_token()
                    .map(|t| t.kind() == SyntaxKind::IDENT && t.text() == "companion")
                    .unwrap_or(false)
            })
        })
}

/// Returns true if `node` (a `KT_CLASS_DECL`) has `enum` in its modifier list.
fn is_enum_class(node: &SyntaxNode) -> bool {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .any(|ml| {
            ml.children_with_tokens().any(|e| {
                e.into_token()
                    .map(|t| t.kind() == SyntaxKind::IDENT && t.text() == "enum")
                    .unwrap_or(false)
            })
        })
}

/// Returns the text range of the `abstract` or `open` token in the modifier list, if present.
fn has_abstract_or_open(node: &SyntaxNode) -> Option<rowan::TextRange> {
    for ml in node
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
    {
        for e in ml.children_with_tokens() {
            if let Some(tok) = e.into_token()
                && tok.kind() == SyntaxKind::IDENT
                && (tok.text() == "abstract" || tok.text() == "open")
            {
                return Some(tok.text_range());
            }
        }
    }
    None
}

/// Returns true if `node` (a `KT_CLASS_DECL`) has `data` in its modifier list.
fn is_data_class(node: &SyntaxNode) -> bool {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .any(|ml| {
            ml.children_with_tokens().any(|e| {
                e.into_token()
                    .map(|t| t.kind() == SyntaxKind::IDENT && t.text() == "data")
                    .unwrap_or(false)
            })
        })
}

/// Returns true if the `KT_CLASS_DECL` has a `KT_PRIMARY_CONSTRUCTOR` child with at least
/// one parameter (non-empty `KT_CLASS_PARAM_LIST`).
fn has_primary_constructor_with_params(node: &SyntaxNode) -> bool {
    let Some(primary_constructor) =
        KtClassDecl::cast(node.clone()).and_then(|class_decl| class_decl.primary_constructor())
    else {
        return false;
    };
    primary_constructor
        .syntax()
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM_LIST)
        .any(|pl| {
            pl.children()
                .any(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM)
        })
}

pub(super) struct ObjectDeclCheck;

impl SyntaxCheck for ObjectDeclCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KCompanionObjectInInvalidContext]
    }

    fn name(&self) -> &'static str {
        "KotlinObjectDeclCheck"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        file: FileId,
        language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        self.visit_with_context(
            node,
            parent_map,
            &SyntaxContext::new(Default::default()),
            file,
            language,
            out,
        );
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _context: &SyntaxContext,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if !is_companion_object(node) {
            return;
        }
        // A companion object is valid directly inside a class or an interface body
        // (legal since Kotlin 1.0 — no `LanguageFeature` gates it; only
        // `@JvmStatic`/`@JvmField` on interface-companion *members* are
        // version-gated at 1.3, not the companion declaration itself) — invalid
        // everywhere else (top-level, inside a function, local, etc.).
        let enclosing_class = node
            .parent()
            .filter(|parent| parent.kind() == SyntaxKind::KT_CLASS_BODY)
            .and_then(|parent| parent.parent())
            .filter(|grandparent| grandparent.kind() == SyntaxKind::KT_CLASS_DECL);
        let invalid = enclosing_class.is_none();
        if invalid {
            out.push(Diagnostic::new(
                DiagnosticKind::KCompanionObjectInInvalidContext,
                node.text_range(),
            ));
        }
    }
}

pub(super) struct InitBlockContextCheck;

impl SyntaxCheck for InitBlockContextCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KInitBlockInInvalidContext]
    }

    fn name(&self) -> &'static str {
        "KotlinInitBlockContextCheck"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        _node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        _out: &mut Vec<Diagnostic>,
    ) {
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        context: &SyntaxContext,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() == SyntaxKind::KT_INIT_BLOCK && !context.kotlin_init_block_allowed() {
            out.push(Diagnostic::new(
                DiagnosticKind::KInitBlockInInvalidContext,
                node.text_range(),
            ));
        }
    }
}

pub(super) struct ClassDeclCheck;

impl SyntaxCheck for ClassDeclCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::KAbstractOrOpenModifierOnEnum,
            DiagnosticKind::KDataClassWithoutPrimaryConstructor,
        ]
    }

    fn name(&self) -> &'static str {
        "KotlinClassDeclCheck"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL {
            return;
        }
        if is_enum_class(node)
            && let Some(range) = has_abstract_or_open(node)
        {
            out.push(Diagnostic::new(
                DiagnosticKind::KAbstractOrOpenModifierOnEnum,
                range,
            ));
        }
        if is_data_class(node) && !has_primary_constructor_with_params(node) {
            out.push(Diagnostic::new(
                DiagnosticKind::KDataClassWithoutPrimaryConstructor,
                node.text_range(),
            ));
        }
    }
}

/// Returns true if `node` (a `KT_CLASS_DECL`) has the `value` or legacy `inline`
/// soft keyword in its modifier list and is a plain class (not an interface,
/// enum class, or annotation class).
fn is_value_class(node: &SyntaxNode) -> bool {
    !is_interface(node)
        && !is_enum_class(node)
        && !is_annotation_class(node)
        && node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
            .any(|ml| {
                ml.children_with_tokens().any(|e| {
                    e.into_token()
                        .map(|t| {
                            t.kind() == SyntaxKind::IDENT && matches!(t.text(), "value" | "inline")
                        })
                        .unwrap_or(false)
                })
            })
}

/// The text range of a `public`/`protected`/`internal` visibility modifier in a
/// constructor's own `KT_MODIFIER_LIST`, if present.
fn constructor_visibility_modifier(ctor: &SyntaxNode) -> Option<rowan::TextRange> {
    ctor.children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .flat_map(|ml| ml.children_with_tokens())
        .filter_map(|e| e.into_token())
        .find(|t| {
            t.kind() == SyntaxKind::IDENT && matches!(t.text(), "public" | "protected" | "internal")
        })
        .map(|t| t.text_range())
}

/// The text range of a `public`/`internal` visibility modifier in a constructor's
/// own `KT_MODIFIER_LIST`, if present. `protected` is intentionally excluded — it
/// is legal on a `sealed` class constructor, unlike an enum's.
fn constructor_public_or_internal_modifier(ctor: &SyntaxNode) -> Option<rowan::TextRange> {
    ctor.children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .flat_map(|ml| ml.children_with_tokens())
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT && matches!(t.text(), "public" | "internal"))
        .map(|t| t.text_range())
}

/// Returns true if `node` (a `KT_CLASS_DECL`) has `sealed` in its modifier list.
fn is_sealed_class(node: &SyntaxNode) -> bool {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .any(|ml| {
            ml.children_with_tokens().any(|e| {
                e.into_token()
                    .map(|t| t.kind() == SyntaxKind::IDENT && t.text() == "sealed")
                    .unwrap_or(false)
            })
        })
}

/// Returns true if `node` (a `KT_CLASS_DECL`) has `annotation` in its modifier list.
fn is_annotation_class(node: &SyntaxNode) -> bool {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .any(|ml| {
            ml.children_with_tokens().any(|e| {
                e.into_token()
                    .map(|t| t.kind() == SyntaxKind::IDENT && t.text() == "annotation")
                    .unwrap_or(false)
            })
        })
}

/// Returns true if `node` (a `KT_CLASS_DECL`) is a `fun interface` — an interface
/// whose `KT_MODIFIER_LIST` carries the hard `KT_FUN_KW` keyword.
fn is_fun_interface(node: &SyntaxNode) -> bool {
    is_interface(node)
        && node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
            .any(|ml| {
                ml.children_with_tokens()
                    .any(|e| e.kind() == SyntaxKind::KT_FUN_KW)
            })
}

/// Returns true if `param` (a `KT_CLASS_PARAM`) carries the `vararg` soft keyword
/// in its modifier list.
fn param_is_vararg(param: &SyntaxNode) -> bool {
    param
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .any(|ml| {
            ml.children_with_tokens().any(|e| {
                e.into_token()
                    .map(|t| t.kind() == SyntaxKind::IDENT && t.text() == "vararg")
                    .unwrap_or(false)
            })
        })
}

/// Returns true if `param` (a `KT_CLASS_PARAM`) declares a property — it carries a
/// `val` or `var` keyword, so the generated `data class` members can reference it.
fn param_is_property(param: &SyntaxNode) -> bool {
    param
        .children_with_tokens()
        .any(|e| matches!(e.kind(), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW))
}

/// Returns true if `param` (a `KT_CLASS_PARAM`) is a read-only `val` property.
fn param_is_val(param: &SyntaxNode) -> bool {
    param
        .children_with_tokens()
        .any(|e| e.kind() == SyntaxKind::KT_VAL_KW)
}

/// Returns true if `param` (a `KT_CLASS_PARAM`) carries the `open` modifier
/// in its modifier list.
fn param_is_open(param: &SyntaxNode) -> bool {
    param
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .any(|ml| {
            ml.children_with_tokens().any(|e| {
                e.into_token()
                    .map(|t| t.kind() == SyntaxKind::IDENT && t.text() == "open")
                    .unwrap_or(false)
            })
        })
}

/// The `IDENT` range of a declaration's `KT_NAME` child (for precise reporting),
/// falling back to the whole node's range.
fn name_range(node: &SyntaxNode) -> rowan::TextRange {
    node.children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME)
        .and_then(|name| {
            name.children_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| t.text_range())
        })
        .unwrap_or_else(|| node.text_range())
}

/// Returns true if `fun_decl` (a `KT_FUN_DECL`) is abstract — it has neither a
/// block body (`KT_BLOCK`) nor an expression body (`=` token).
fn is_abstract_fun(fun_decl: &SyntaxNode) -> bool {
    let has_block = fun_decl
        .children()
        .any(|c| c.kind() == SyntaxKind::KT_BLOCK);
    let has_expr_body = fun_decl
        .children_with_tokens()
        .any(|e| e.kind() == SyntaxKind::EQ);
    !has_block && !has_expr_body
}

/// K14005 — a `constructor` declared on an `object` or `interface`, where
/// constructors are never permitted. Covers both a **secondary** constructor
/// (`KT_SECONDARY_CONSTRUCTOR`, whose owner is its `KT_CLASS_BODY` grandparent)
/// and a **primary** constructor (`KT_PRIMARY_CONSTRUCTOR`, a direct child of the
/// declaration). The parser only builds a primary-constructor node when the source
/// actually wrote `(...)`/`constructor`, so a normal interface/object is untouched.
pub(super) struct ConstructorInObjectOrInterface;

impl SyntaxCheck for ConstructorInObjectOrInterface {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KConstructorInObjectOrInterface]
    }

    fn name(&self) -> &'static str {
        "KConstructorInObjectOrInterface"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        // Resolve the owning declaration: a secondary constructor sits in the
        // class body (grandparent); a primary constructor is a direct child.
        let owner = match node.kind() {
            SyntaxKind::KT_SECONDARY_CONSTRUCTOR => node
                .parent()
                .filter(|p| p.kind() == SyntaxKind::KT_CLASS_BODY)
                .and_then(|body| body.parent()),
            SyntaxKind::KT_PRIMARY_CONSTRUCTOR => node.parent(),
            _ => return,
        };
        let Some(owner) = owner else {
            return;
        };
        let invalid = match owner.kind() {
            SyntaxKind::KT_OBJECT_DECL | SyntaxKind::KT_OBJECT_LITERAL => true,
            SyntaxKind::KT_CLASS_DECL => is_interface(&owner),
            _ => false,
        };
        if invalid {
            // Report at the `constructor` keyword token, not the whole node
            // (which carries leading trivia).
            let range = node
                .children_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT && t.text() == "constructor")
                .map(|t| t.text_range())
                .unwrap_or_else(|| node.text_range());
            out.push(Diagnostic::new(
                DiagnosticKind::KConstructorInObjectOrInterface,
                range,
            ));
        }
    }
}

/// K14007 — a `fun interface` that does not have exactly one abstract method.
/// Dispatched on `KT_CLASS_DECL`.
pub(super) struct FunInterfaceInvalidMembers;

impl SyntaxCheck for FunInterfaceInvalidMembers {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KFunInterfaceInvalidMembers]
    }

    fn name(&self) -> &'static str {
        "KFunInterfaceInvalidMembers"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_fun_interface(node) {
            return;
        }
        let abstract_methods = node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
            .flat_map(|body| body.children())
            .filter(|c| c.kind() == SyntaxKind::KT_FUN_DECL && is_abstract_fun(c))
            .count();
        // A `fun interface` with supertypes (e.g. `fun interface I : Base` or
        // `fun interface Foo : () -> Int`) can inherit its single abstract
        // method, which this CST-only check cannot count; only flag zero
        // declared abstract methods when no supertype is listed.
        let has_supertypes = node.children().any(|c| {
            c.kind() == SyntaxKind::KT_SUPER_TYPE_LIST
                && c.children()
                    .any(|s| s.kind() == SyntaxKind::KT_DELEGATION_SPECIFIER)
        });
        if abstract_methods > 1 || (abstract_methods == 0 && !has_supertypes) {
            out.push(Diagnostic::new(
                DiagnosticKind::KFunInterfaceInvalidMembers,
                name_range(node),
            ));
        }
    }
}

/// Returns true if `prop` (a `KT_PROPERTY_DECL`) is abstract — it has no
/// initializer, no delegate, and no accessor with a body.
///
/// "Abstract" here mirrors [`is_abstract_fun`]: a property is concrete if it
/// carries any implementation. The disambiguations that keep this sound:
/// - a **direct-child** `EQ` is a property initializer (`val x = 1`); an `EQ`
///   nested inside a `KT_GETTER`/`KT_SETTER` is an expression-body accessor and
///   is handled by the accessor check instead;
/// - a `KT_PROPERTY_DELEGATE` (`by ...`) supplies the implementation;
/// - a `KT_GETTER`/`KT_SETTER` that contains a `KT_BLOCK` or an `EQ` has an
///   accessor body, so the property is concrete.
fn is_abstract_property(prop: &SyntaxNode) -> bool {
    let has_initializer = prop
        .children_with_tokens()
        .any(|e| e.kind() == SyntaxKind::EQ);
    let has_delegate = prop
        .children()
        .any(|c| c.kind() == SyntaxKind::KT_PROPERTY_DELEGATE);
    let has_accessor_body = prop
        .children()
        .filter(|c| matches!(c.kind(), SyntaxKind::KT_GETTER | SyntaxKind::KT_SETTER))
        .any(|accessor| {
            accessor
                .children_with_tokens()
                .any(|e| matches!(e.kind(), SyntaxKind::KT_BLOCK | SyntaxKind::EQ))
        });
    !has_initializer && !has_delegate && !has_accessor_body
}

/// K14015 — a `fun interface` that declares an abstract property. A functional
/// interface may carry only its single abstract method plus non-abstract members;
/// an abstract property is never permitted. Pure CST, dispatched on
/// `KT_CLASS_DECL` and guarded by [`is_fun_interface`]. One diagnostic is emitted
/// per offending property, at the property name.
pub(super) struct FunInterfaceAbstractProperty;

impl SyntaxCheck for FunInterfaceAbstractProperty {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KFunInterfaceAbstractProperty]
    }

    fn name(&self) -> &'static str {
        "KFunInterfaceAbstractProperty"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_fun_interface(node) {
            return;
        }
        for prop in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
            .flat_map(|body| body.children())
            .filter(|c| c.kind() == SyntaxKind::KT_PROPERTY_DECL && is_abstract_property(c))
        {
            out.push(Diagnostic::new(
                DiagnosticKind::KFunInterfaceAbstractProperty,
                name_range(&prop),
            ));
        }
    }
}

/// K14016 — a `fun interface` whose abstract method declares type parameters.
/// The single abstract method of a functional interface must be non-generic (so
/// it can back a SAM conversion). Pure CST: dispatched on `KT_CLASS_DECL`, guarded
/// by [`is_fun_interface`], it flags each abstract `KT_FUN_DECL` that carries a
/// `KT_TYPE_PARAM_LIST`, at the method name.
pub(super) struct FunInterfaceAbstractMethodWithTypeParameters;

impl SyntaxCheck for FunInterfaceAbstractMethodWithTypeParameters {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KFunInterfaceAbstractMethodWithTypeParameters]
    }

    fn name(&self) -> &'static str {
        "KFunInterfaceAbstractMethodWithTypeParameters"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_fun_interface(node) {
            return;
        }
        for fun_decl in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
            .flat_map(|body| body.children())
            .filter(|c| c.kind() == SyntaxKind::KT_FUN_DECL && is_abstract_fun(c))
        {
            let has_type_params = fun_decl
                .children()
                .any(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM_LIST);
            if has_type_params {
                out.push(Diagnostic::new(
                    DiagnosticKind::KFunInterfaceAbstractMethodWithTypeParameters,
                    name_range(&fun_decl),
                ));
            }
        }
    }
}

/// K14017 — a `fun interface` whose abstract method has a parameter with a
/// default value. A SAM-convertible abstract method cannot carry defaults. Pure
/// CST: dispatched on `KT_CLASS_DECL`, guarded by [`is_fun_interface`], it flags
/// each abstract `KT_FUN_DECL` whose `KT_PARAM_LIST` holds a `KT_PARAM` with a
/// direct-child `EQ` (a default value), at the offending parameter.
pub(super) struct FunInterfaceAbstractMethodWithDefaultValue;

impl SyntaxCheck for FunInterfaceAbstractMethodWithDefaultValue {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KFunInterfaceAbstractMethodWithDefaultValue]
    }

    fn name(&self) -> &'static str {
        "KFunInterfaceAbstractMethodWithDefaultValue"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_fun_interface(node) {
            return;
        }
        for fun_decl in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
            .flat_map(|body| body.children())
            .filter(|c| c.kind() == SyntaxKind::KT_FUN_DECL && is_abstract_fun(c))
        {
            for param in fun_decl
                .children()
                .filter(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
                .flat_map(|list| list.children())
                .filter(|c| c.kind() == SyntaxKind::KT_PARAM)
            {
                let has_default = param
                    .children_with_tokens()
                    .any(|e| e.kind() == SyntaxKind::EQ);
                if has_default {
                    out.push(Diagnostic::new(
                        DiagnosticKind::KFunInterfaceAbstractMethodWithDefaultValue,
                        name_range(&param),
                    ));
                }
            }
        }
    }
}

/// K14008 — an `enum class` that declares type parameters, which enums never
/// permit. Dispatched on `KT_CLASS_DECL`.
pub(super) struct TypeParametersInEnum;

impl SyntaxCheck for TypeParametersInEnum {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KTypeParametersInEnum]
    }

    fn name(&self) -> &'static str {
        "KTypeParametersInEnum"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_enum_class(node) {
            return;
        }
        if let Some(type_params) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM_LIST)
        {
            out.push(Diagnostic::new(
                DiagnosticKind::KTypeParametersInEnum,
                type_params.text_range(),
            ));
        }
    }
}

/// K14014 — an `object` declaration that declares type parameters, which objects
/// (named or companion) never permit. Object *expressions* are a different node kind
/// and are excluded. Dispatched on `KT_OBJECT_DECL`.
pub(super) struct TypeParametersInObject;

impl SyntaxCheck for TypeParametersInObject {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KTypeParametersInObject]
    }

    fn name(&self) -> &'static str {
        "KTypeParametersInObject"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_OBJECT_DECL {
            return;
        }
        if let Some(type_params) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM_LIST)
        {
            out.push(Diagnostic::new(
                DiagnosticKind::KTypeParametersInObject,
                type_params.text_range(),
            ));
        }
    }
}

/// K14009 — an `annotation class` that declares function or property members in its
/// body (only primary-constructor `val` parameters are permitted). Dispatched on
/// `KT_CLASS_DECL`; one diagnostic per offending member.
pub(super) struct AnnotationClassMember;

impl SyntaxCheck for AnnotationClassMember {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KAnnotationClassMember]
    }

    fn name(&self) -> &'static str {
        "KAnnotationClassMember"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_annotation_class(node) {
            return;
        }
        for member in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
            .flat_map(|body| body.children())
            .filter(|c| {
                matches!(
                    c.kind(),
                    SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_PROPERTY_DECL
                )
            })
        {
            let name = member
                .children()
                .find(|c| c.kind() == SyntaxKind::KT_NAME)
                .and_then(|n| {
                    n.children_with_tokens()
                        .filter_map(|e| e.into_token())
                        .find(|t| t.kind() == SyntaxKind::IDENT)
                        .map(|t| t.text().to_string())
                })
                .unwrap_or_default();
            out.push(Diagnostic::with_args(
                DiagnosticKind::KAnnotationClassMember,
                name_range(&member),
                [smol_str::SmolStr::new(name)],
            ));
        }
    }
}

/// K14012 — an `annotation class` declares an explicit supertype. Kotlin annotation
/// classes implicitly extend `kotlin.Annotation` and may not list any supertype.
/// Purely structural: any `KT_DELEGATION_SPECIFIER` under an annotation class is
/// illegal regardless of what it resolves to. Dispatched on `KT_CLASS_DECL`.
pub(super) struct AnnotationClassSupertype;

impl SyntaxCheck for AnnotationClassSupertype {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KAnnotationClassSupertype]
    }

    fn name(&self) -> &'static str {
        "KAnnotationClassSupertype"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_annotation_class(node) {
            return;
        }
        let Some(list) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_SUPER_TYPE_LIST)
        else {
            return;
        };
        if !list
            .children()
            .any(|c| c.kind() == SyntaxKind::KT_DELEGATION_SPECIFIER)
        {
            return;
        }
        let name = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_NAME)
            .and_then(|n| {
                n.children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| t.kind() == SyntaxKind::IDENT)
                    .map(|t| t.text().to_string())
            })
            .unwrap_or_default();
        out.push(Diagnostic::with_args(
            DiagnosticKind::KAnnotationClassSupertype,
            list.text_range(),
            [smol_str::SmolStr::new(name)],
        ));
    }
}

/// Whether `node` sits inside an executable scope — a statement block or a
/// lambda body — rather than at the top level or a class/object/interface body.
/// Any `KT_BLOCK` or `KT_LAMBDA_EXPR` on the ancestor chain marks a *local*
/// declaration; class/object/interface bodies are `KT_CLASS_BODY`, never
/// `KT_BLOCK`, so a legitimate (possibly nested) member is not flagged, while a
/// declaration nested inside a *local* class still is.
fn is_in_executable_scope(node: &SyntaxNode) -> bool {
    node.ancestors().any(|anc| {
        matches!(
            anc.kind(),
            SyntaxKind::KT_BLOCK | SyntaxKind::KT_LAMBDA_EXPR
        )
    })
}

/// The simple name (`KT_NAME` → `IDENT`) of a declaration node.
fn decl_name(node: &SyntaxNode) -> Option<(SmolStr, rowan::TextRange)> {
    let name_node = node.children().find(|c| c.kind() == SyntaxKind::KT_NAME)?;
    let ident = name_node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)?;
    Some((SmolStr::new(ident.text()), name_node.text_range()))
}

/// K14019 — an `annotation class` declared inside an executable scope (a function
/// body, initializer, getter/setter, or lambda), which Kotlin never permits.
/// Purely structural (see [`is_in_executable_scope`]): an annotation class is
/// legal only at the top level or as a (possibly nested) member of a
/// class/object/interface. Dispatched on `KT_CLASS_DECL`; the declared-member and
/// supertype facets are [`AnnotationClassMember`] / [`AnnotationClassSupertype`].
pub(super) struct LocalAnnotationClass;

impl SyntaxCheck for LocalAnnotationClass {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KLocalAnnotationClass]
    }

    fn name(&self) -> &'static str {
        "KLocalAnnotationClass"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_annotation_class(node) {
            return;
        }
        if !is_in_executable_scope(node) {
            return;
        }
        if let Some((name, range)) = decl_name(node) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KLocalAnnotationClass,
                range,
                [name],
            ));
        }
    }
}

/// K14020 — a `value`/inline class declared inside an executable scope, which
/// Kotlin never permits: a value class must be final and top-level or a nested
/// (non-inner) member, never local. Purely structural (see
/// [`is_in_executable_scope`]), and sound across all language versions since a
/// local value class has always been illegal. Dispatched on `KT_CLASS_DECL`; the
/// constructor-parameter facet is [`ValueClassInvalidParameters`].
pub(super) struct LocalValueClass;

impl SyntaxCheck for LocalValueClass {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KLocalValueClass]
    }

    fn name(&self) -> &'static str {
        "KLocalValueClass"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_value_class(node) {
            return;
        }
        if !is_in_executable_scope(node) {
            return;
        }
        if let Some((name, range)) = decl_name(node) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KLocalValueClass,
                range,
                [name],
            ));
        }
    }
}

/// Returns the `componentN` index (`1..`) encoded in `name`, if `name` is
/// exactly `component` followed by a positive base-10 integer without leading
/// zeros (`component1`, `component2`, ... — excluding `component0`,
/// `component01`, and non-numeric names).
fn component_index(name: &str) -> Option<u32> {
    let digits = name.strip_prefix("component")?;
    if digits.is_empty() || digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// Normalized non-trivia token text of a parameter's type child (the node
/// after `:`), used to detect identical written parameter types in CST checks.
fn param_type_key(param: &SyntaxNode) -> Option<String> {
    let mut after_colon = false;
    for elem in param.children_with_tokens() {
        match elem {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::COLON => after_colon = true,
            rowan::NodeOrToken::Node(n) if after_colon => {
                let text: String = n
                    .descendants_with_tokens()
                    .filter_map(|e| e.into_token())
                    .filter(|t| !t.kind().is_trivia())
                    .map(|t| t.text().to_string())
                    .collect();
                // A Kotlin vararg parameter has an array type. Its written
                // element type alone cannot match a generated copy parameter.
                return (!text.is_empty()).then(|| {
                    if param_is_vararg(param) {
                        format!("vararg {text}")
                    } else {
                        text
                    }
                });
            }
            _ => {}
        }
    }
    None
}

/// Returns true if `fun_decl` declares a receiver type (`fun Receiver.name(...)`).
fn fun_has_extension_receiver(fun_decl: &SyntaxNode) -> bool {
    for elem in fun_decl.children_with_tokens() {
        match elem {
            rowan::NodeOrToken::Node(n) if n.kind() == SyntaxKind::KT_NAME => return false,
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::DOT => return true,
            _ => {}
        }
    }
    false
}

/// K14021 — a `data class` declares a `copy` or `componentN` member in its own
/// body with the same signature as the compiler-synthesized member. Pure CST,
/// own class body only: the inherited-member generalization of this rule is
/// `K14033 DataClassInheritedMemberConflict` in `vlie-analysis`.
///
/// Only applies to a `data class` with a primary constructor of `N` parameters:
/// - a non-extension `componentI()` (`1 <= I <= N`) with 0 parameters always
///   conflicts with the synthesized `componentI()`;
/// - a non-extension `copy(...)` with `N` parameters whose written parameter
///   types match the primary constructor's parameters conflicts with the
///   synthesized `copy(...)`;
/// - overloads with a different arity or different parameter types (such as
///   `fun copy() = ...` or `fun component1(extra: Int) = ...`) are legal in
///   Kotlin and left alone.
///
/// Dispatched on `KT_CLASS_DECL`; one diagnostic per offending member.
pub(super) struct DataClassOwnMemberConflict;

impl SyntaxCheck for DataClassOwnMemberConflict {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KDataClassOwnMemberConflict]
    }

    fn name(&self) -> &'static str {
        "KDataClassOwnMemberConflict"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL
            || !is_data_class(node)
            || !has_primary_constructor_with_params(node)
        {
            return;
        }
        let Some(primary) =
            KtClassDecl::cast(node.clone()).and_then(|class_decl| class_decl.primary_constructor())
        else {
            return;
        };
        let ctor_params: Vec<SyntaxNode> = primary
            .syntax()
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM_LIST)
            .flat_map(|pl| pl.children())
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM)
            .collect();
        let n = ctor_params.len();
        let ctor_types: Vec<Option<String>> = ctor_params.iter().map(param_type_key).collect();

        for fun_decl in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
            .flat_map(|body| body.children())
            .filter(|c| c.kind() == SyntaxKind::KT_FUN_DECL)
        {
            // An extension, or a generic function, has another signature than
            // the generated member.
            if fun_has_extension_receiver(&fun_decl)
                || fun_decl
                    .children()
                    .any(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM_LIST)
            {
                continue;
            }
            let Some((member_name, range)) = decl_name(&fun_decl) else {
                continue;
            };
            let params: Vec<SyntaxNode> = fun_decl
                .children()
                .filter(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
                .flat_map(|pl| pl.children())
                .filter(|c| c.kind() == SyntaxKind::KT_PARAM)
                .collect();
            let conflict = if member_name == "copy" {
                params.len() == n
                    && params.iter().zip(&ctor_types).all(|(param, ctor_ty)| {
                        ctor_ty.as_ref().is_some_and(|expected| {
                            param_type_key(param).as_ref() == Some(expected)
                        })
                    })
            } else if let Some(idx) = component_index(&member_name) {
                idx >= 1 && idx <= n as u32 && params.is_empty()
            } else {
                false
            };
            if conflict {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KDataClassOwnMemberConflict,
                    range,
                    [member_name],
                ));
            }
        }
    }
}

/// K14022 — a `value`/inline class carrying an `abstract` or `open` modifier,
/// which is never valid: value classes are always implicitly final. Mirrors
/// [`AbstractOrOpenModifierOnEnum`]'s `has_abstract_or_open` check, for
/// [`is_value_class`] instead of [`is_enum_class`]. Dispatched on
/// `KT_CLASS_DECL`.
pub(super) struct ValueClassNotFinal;

impl SyntaxCheck for ValueClassNotFinal {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KValueClassNotFinal]
    }

    fn name(&self) -> &'static str {
        "KValueClassNotFinal"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_value_class(node) {
            return;
        }
        if let Some(range) = has_abstract_or_open(node) {
            out.push(Diagnostic::new(DiagnosticKind::KValueClassNotFinal, range));
        }
    }
}

/// Returns the text range of the `inner` soft-keyword token in `node`'s
/// modifier list, if present.
fn has_inner_modifier(node: &SyntaxNode) -> Option<rowan::TextRange> {
    for ml in node
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
    {
        for e in ml.children_with_tokens() {
            if let Some(tok) = e.into_token()
                && tok.kind() == SyntaxKind::IDENT
                && tok.text() == "inner"
            {
                return Some(tok.text_range());
            }
        }
    }
    None
}

/// K14023 — a `value`/inline class carrying the `inner` modifier. A value
/// class has no run-time identity to tie to an outer instance, so it can never
/// be inner. Distinct from the local-scope facet
/// [`LocalValueClass`] (`K14020`): that flags a value class declared inside an
/// executable scope, not the `inner` modifier on an otherwise legal nested
/// class. Dispatched on `KT_CLASS_DECL`.
pub(super) struct InnerValueClass;

impl SyntaxCheck for InnerValueClass {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KInnerValueClass]
    }

    fn name(&self) -> &'static str {
        "KInnerValueClass"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_value_class(node) {
            return;
        }
        if let Some(range) = has_inner_modifier(node) {
            out.push(Diagnostic::new(DiagnosticKind::KInnerValueClass, range));
        }
    }
}

/// K14024, K14037 — a `value`/inline class declares a property with a
/// direct-child initializer (a backing field, K14024) or a `by` delegate
/// (K14037) in its body. A value class may have `init`
/// blocks (legal since Kotlin 1.4.30) and computed (getter-only, no backing
/// field) members, but not body properties with backing fields. Matches the
/// direct-child-`EQ` disambiguation [`is_abstract_property`] uses to tell an
/// initializer from an expression-body getter. Dispatched on `KT_CLASS_DECL`;
/// one diagnostic per offending property.
pub(super) struct ValueClassInvalidMember;

impl SyntaxCheck for ValueClassInvalidMember {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::KValueClassBackingField,
            DiagnosticKind::KValueClassDelegatedProperty,
        ]
    }

    fn name(&self) -> &'static str {
        "KValueClassInvalidMember"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_value_class(node) {
            return;
        }
        let Some(body) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
        else {
            return;
        };
        for member in body.children() {
            if member.kind() == SyntaxKind::KT_PROPERTY_DECL {
                let member_name = decl_name(&member).map(|(n, _)| n).unwrap_or_default();
                let has_initializer = member
                    .children_with_tokens()
                    .any(|e| e.kind() == SyntaxKind::EQ);
                let is_delegated = member
                    .children()
                    .any(|c| c.kind() == SyntaxKind::KT_PROPERTY_DELEGATE);
                let kind = if is_delegated {
                    DiagnosticKind::KValueClassDelegatedProperty
                } else if has_initializer {
                    DiagnosticKind::KValueClassBackingField
                } else {
                    continue;
                };
                out.push(Diagnostic::with_args(
                    kind,
                    name_range(&member),
                    [smol_str::format_smolstr!("'{member_name}'")],
                ));
            }
        }
    }
}

/// Returns `(min_required, max_total)` parameter arity for a constructor's
/// parameter list, or `None` if any parameter is `vararg` (unbounded arity).
fn constructor_arity_range(
    ctor: &SyntaxNode,
    param_list_kind: SyntaxKind,
    param_kind: SyntaxKind,
) -> Option<(usize, usize)> {
    let params: Vec<SyntaxNode> = ctor
        .children()
        .filter(|c| c.kind() == param_list_kind)
        .flat_map(|pl| pl.children())
        .filter(|c| c.kind() == param_kind)
        .collect();
    if params.iter().any(param_is_vararg) {
        return None;
    }
    let min = params
        .iter()
        .filter(|p| !p.children_with_tokens().any(|e| e.kind() == SyntaxKind::EQ))
        .count();
    Some((min, params.len()))
}

/// K14027 — an enum entry's constructor-call argument count is incompatible
/// with every constructor declared on the enum class (primary, secondary, or
/// the implicit zero-argument primary constructor when no constructors are
/// declared). Pure CST arity check, no resolution: bails if any constructor has
/// a `vararg` parameter; per entry, a spread (`*args`) or a lambda argument
/// bails that entry only. Dispatched on `KT_CLASS_DECL`.
pub(super) struct EnumEntryConstructorArityMismatch;

impl SyntaxCheck for EnumEntryConstructorArityMismatch {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KEnumEntryConstructorArityMismatch]
    }

    fn name(&self) -> &'static str {
        "KEnumEntryConstructorArityMismatch"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_enum_class(node) {
            return;
        }
        let Some((class_name, _)) = decl_name(node) else {
            return;
        };
        let Some(body) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
        else {
            return;
        };

        let mut ranges = Vec::new();
        if let Some(primary) =
            KtClassDecl::cast(node.clone()).and_then(|class_decl| class_decl.primary_constructor())
        {
            let Some(range) = constructor_arity_range(
                primary.syntax(),
                SyntaxKind::KT_CLASS_PARAM_LIST,
                SyntaxKind::KT_CLASS_PARAM,
            ) else {
                return;
            };
            ranges.push(range);
        }
        for secondary in body
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_SECONDARY_CONSTRUCTOR)
        {
            let Some(range) = constructor_arity_range(
                &secondary,
                SyntaxKind::KT_PARAM_LIST,
                SyntaxKind::KT_PARAM,
            ) else {
                return;
            };
            ranges.push(range);
        }
        if ranges.is_empty() {
            // An enum with neither a primary nor any secondary constructor has
            // an implicit zero-argument primary constructor.
            ranges.push((0, 0));
        }

        ranges.sort_unstable();
        ranges.dedup();
        let mut max_end = 0;
        let prefix_maxima: Vec<usize> = ranges
            .iter()
            .map(|&(_, hi)| {
                max_end = max_end.max(hi);
                max_end
            })
            .collect();
        let matches_any = |count: usize| {
            let end = ranges.partition_point(|&(lo, _)| lo <= count);
            end.checked_sub(1)
                .is_some_and(|index| count <= prefix_maxima[index])
        };
        let display_ranges = &ranges;
        let expected_arity = SmolStr::new(
            display_ranges
                .iter()
                .map(|&(lo, hi)| {
                    if lo == hi {
                        lo.to_string()
                    } else {
                        format!("{lo}..{hi}")
                    }
                })
                .collect::<Vec<_>>()
                .join(" or "),
        );

        for entry in body
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_ENUM_ENTRY)
        {
            let Some((entry_name, entry_range)) = decl_name(&entry) else {
                continue;
            };
            let Some(arg_list) = entry
                .children()
                .find(|c| c.kind() == SyntaxKind::KT_VALUE_ARG_LIST)
            else {
                if !matches_any(0) {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::KEnumEntryConstructorArityMismatch,
                        entry_range,
                        [
                            entry_name,
                            SmolStr::new_static("0"),
                            class_name.clone(),
                            expected_arity.clone(),
                        ],
                    ));
                }
                continue;
            };
            let args: Vec<SyntaxNode> = arg_list
                .children()
                .filter(|c| c.kind() == SyntaxKind::KT_VALUE_ARG)
                .collect();
            let bail = args.iter().any(|a| {
                a.children().any(|c| {
                    matches!(
                        c.kind(),
                        SyntaxKind::KT_SPREAD_EXPR | SyntaxKind::KT_LAMBDA_EXPR
                    )
                })
            });
            if bail {
                continue;
            }
            let count = args.len();
            if !matches_any(count) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KEnumEntryConstructorArityMismatch,
                    entry_range,
                    [
                        entry_name,
                        SmolStr::new(count.to_string()),
                        class_name.clone(),
                        expected_arity.clone(),
                    ],
                ));
            }
        }
    }
}

/// K24004 — a class that initializes a supertype in its supertype list while
/// having no primary constructor, only secondary ones.
///
/// A supertype initializer call (`: Base(1)` / `: Base()`) belongs to the
/// primary constructor. A class with an explicit primary constructor carries a
/// `KT_PRIMARY_CONSTRUCTOR` node; a class with *no* constructors at all has an
/// implicit primary constructor, for which `: Base(1)` is legal. Only when the
/// class has secondary constructors *and* no primary constructor is the
/// supertype-initializer call orphaned — each secondary constructor must instead
/// initialize the supertype with `super(...)`. Pure CST, dispatched on
/// `KT_CLASS_DECL`.
pub(super) struct SupertypeInitializedWithoutPrimaryConstructor;

impl SyntaxCheck for SupertypeInitializedWithoutPrimaryConstructor {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KSupertypeInitializedWithoutPrimaryConstructor]
    }

    fn name(&self) -> &'static str {
        "KSupertypeInitializedWithoutPrimaryConstructor"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        // Only a class — an interface never initializes a supertype (that is the
        // separate `SUPERTYPE_INITIALIZED_IN_INTERFACE` rule), and objects are
        // `KT_OBJECT_DECL`, not visited here.
        if node.kind() != SyntaxKind::KT_CLASS_DECL || is_interface(node) {
            return;
        }
        // An explicit primary constructor owns the supertype initializer — legal.
        if node
            .children()
            .any(|c| c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
        {
            return;
        }
        // With no secondary constructors either, the class has an implicit primary
        // constructor and the initializer is legal — require a secondary one.
        let has_secondary = node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
            .flat_map(|body| body.children())
            .any(|c| c.kind() == SyntaxKind::KT_SECONDARY_CONSTRUCTOR);
        if !has_secondary {
            return;
        }
        // Flag each supertype that carries an initializer call (`KT_VALUE_ARG_LIST`).
        let Some(list) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_SUPER_TYPE_LIST)
        else {
            return;
        };
        for spec in list
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_DELEGATION_SPECIFIER)
        {
            if spec
                .children()
                .any(|c| c.kind() == SyntaxKind::KT_VALUE_ARG_LIST)
            {
                out.push(Diagnostic::new(
                    DiagnosticKind::KSupertypeInitializedWithoutPrimaryConstructor,
                    spec.text_range(),
                ));
            }
        }
    }
}

/// K14010 — a `value`/inline class whose primary constructor does not have exactly
/// one read-only (`val`) parameter. Dispatched on `KT_CLASS_DECL`.
pub(super) struct ValueClassInvalidParameters;

impl SyntaxCheck for ValueClassInvalidParameters {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KValueClassInvalidParameters]
    }

    fn name(&self) -> &'static str {
        "KValueClassInvalidParameters"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_value_class(node) {
            return;
        }
        let params: Vec<SyntaxNode> = KtClassDecl::cast(node.clone())
            .and_then(|class_decl| class_decl.primary_constructor())
            .map(|pc| {
                pc.syntax()
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM_LIST)
                    .flat_map(|pl| pl.children())
                    .filter(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM)
                    .collect()
            })
            .unwrap_or_default();
        // Exactly one parameter, and it must be a final (non-open), non-vararg read-only (`val`) property.
        let valid = params.len() == 1
            && param_is_val(&params[0])
            && !param_is_vararg(&params[0])
            && !param_is_open(&params[0]);
        if !valid {
            out.push(Diagnostic::new(
                DiagnosticKind::KValueClassInvalidParameters,
                name_range(node),
            ));
        }
    }
}

/// K14011 — an enum constructor (primary or secondary) carrying an explicit
/// visibility modifier, which is forbidden because enum constructors are implicitly
/// private. Dispatched on `KT_CLASS_DECL`; one diagnostic per offending constructor.
pub(super) struct NonPrivateConstructorInEnum;

impl SyntaxCheck for NonPrivateConstructorInEnum {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KNonPrivateConstructorInEnum]
    }

    fn name(&self) -> &'static str {
        "KNonPrivateConstructorInEnum"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_enum_class(node) {
            return;
        }
        // The primary constructor is a direct child; secondary constructors live in
        // the class body.
        let constructors = node.children().filter(|c| {
            c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR || c.kind() == SyntaxKind::KT_CLASS_BODY
        });
        for c in constructors {
            if c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR {
                if let Some(range) = constructor_visibility_modifier(&c) {
                    out.push(Diagnostic::new(
                        DiagnosticKind::KNonPrivateConstructorInEnum,
                        range,
                    ));
                }
            } else {
                for secondary in c
                    .children()
                    .filter(|m| m.kind() == SyntaxKind::KT_SECONDARY_CONSTRUCTOR)
                {
                    if let Some(range) = constructor_visibility_modifier(&secondary) {
                        out.push(Diagnostic::new(
                            DiagnosticKind::KNonPrivateConstructorInEnum,
                            range,
                        ));
                    }
                }
            }
        }
    }
}

/// K14013 — a `sealed` class constructor (primary or secondary) declared `public`
/// or `internal`. A sealed class's constructors may only be `private` or
/// `protected`. Purely structural; dispatched on `KT_CLASS_DECL`.
pub(super) struct NonPrivateOrProtectedConstructorInSealed;

impl SyntaxCheck for NonPrivateOrProtectedConstructorInSealed {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KNonPrivateOrProtectedConstructorInSealed]
    }

    fn name(&self) -> &'static str {
        "KNonPrivateOrProtectedConstructorInSealed"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_sealed_class(node) {
            return;
        }
        // The primary constructor is a direct child; secondary constructors live in
        // the class body.
        for c in node.children().filter(|c| {
            c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR || c.kind() == SyntaxKind::KT_CLASS_BODY
        }) {
            if c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR {
                if let Some(range) = constructor_public_or_internal_modifier(&c) {
                    out.push(Diagnostic::new(
                        DiagnosticKind::KNonPrivateOrProtectedConstructorInSealed,
                        range,
                    ));
                }
            } else {
                for secondary in c
                    .children()
                    .filter(|m| m.kind() == SyntaxKind::KT_SECONDARY_CONSTRUCTOR)
                {
                    if let Some(range) = constructor_public_or_internal_modifier(&secondary) {
                        out.push(Diagnostic::new(
                            DiagnosticKind::KNonPrivateOrProtectedConstructorInSealed,
                            range,
                        ));
                    }
                }
            }
        }
    }
}

/// K24003 — an enum secondary constructor delegates to a superclass constructor
/// with `super(...)`. Enum classes implicitly extend `kotlin.Enum` with a synthetic
/// superclass constructor that can never be delegated to explicitly. Purely
/// structural; dispatched on `KT_CLASS_DECL`.
pub(super) struct DelegationSuperCallInEnumConstructor;

impl SyntaxCheck for DelegationSuperCallInEnumConstructor {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KDelegationSuperCallInEnumConstructor]
    }

    fn name(&self) -> &'static str {
        "KDelegationSuperCallInEnumConstructor"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_enum_class(node) {
            return;
        }
        // Secondary constructors live in the class body; only they carry a
        // delegation call (`: super(...)` / `: this(...)`).
        for sec in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
            .flat_map(|body| body.children())
            .filter(|c| c.kind() == SyntaxKind::KT_SECONDARY_CONSTRUCTOR)
        {
            if let Some(call) = sec
                .children()
                .find(|c| c.kind() == SyntaxKind::KT_CONSTRUCTOR_DELEGATION_CALL)
                && call
                    .children_with_tokens()
                    .any(|c| c.kind() == SyntaxKind::KT_SUPER_KW)
            {
                out.push(Diagnostic::new(
                    DiagnosticKind::KDelegationSuperCallInEnumConstructor,
                    call.text_range(),
                ));
            }
        }
    }
}

pub(super) struct MultipleCompanionObjects;

impl SyntaxCheck for MultipleCompanionObjects {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KMultipleCompanionObjects]
    }

    fn name(&self) -> &'static str {
        "KMultipleCompanionObjects"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_BODY {
            return;
        }
        let mut seen_companion = false;
        for companion in node
            .children()
            .filter(|c| is_companion_object(c as &SyntaxNode))
        {
            if seen_companion {
                out.push(Diagnostic::new(
                    DiagnosticKind::KMultipleCompanionObjects,
                    companion.text_range(),
                ));
            } else {
                seen_companion = true;
            }
        }
    }
}

#[cfg(test)]
pub(super) struct CompanionObjectInInvalidContext;

#[cfg(test)]
impl SyntaxCheck for CompanionObjectInInvalidContext {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KCompanionObjectInInvalidContext]
    }

    fn name(&self) -> &'static str {
        "KCompanionObjectInInvalidContext"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        // A companion object is a KT_OBJECT_DECL with `companion` in its modifier list.
        if !is_companion_object(node) {
            return;
        }
        // Valid only when the direct parent chain is: KT_CLASS_BODY → KT_CLASS_DECL.
        let truly_valid = parent_map
            .ancestors(node)
            .find_map(|ancestor| match ancestor.kind() {
                SyntaxKind::KT_CLASS_BODY => {
                    let grandparent_kind = ancestor.parent().map(|p| p.kind());
                    match grandparent_kind {
                        Some(SyntaxKind::KT_CLASS_DECL) => Some(true),
                        _ => Some(false),
                    }
                }
                SyntaxKind::KT_SOURCE_FILE => Some(false),
                SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_ANONYMOUS_FUN_EXPR => Some(false),
                _ => None,
            });

        if truly_valid != Some(true) {
            out.push(Diagnostic::new(
                DiagnosticKind::KCompanionObjectInInvalidContext,
                node.text_range(),
            ));
        }
    }
}

#[cfg(test)]
pub(super) struct InitBlockInInvalidContext;

#[cfg(test)]
impl SyntaxCheck for InitBlockInInvalidContext {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KInitBlockInInvalidContext]
    }

    fn name(&self) -> &'static str {
        "KInitBlockInInvalidContext"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_INIT_BLOCK {
            return;
        }
        // `init` is valid inside a `KT_CLASS_DECL` (non-interface), `KT_OBJECT_DECL`,
        // or an enum body (which is a `KT_CLASS_BODY`). Invalid inside interfaces and
        // at file level.
        let valid = parent_map
            .ancestors(node)
            .find_map(|ancestor| match ancestor.kind() {
                SyntaxKind::KT_CLASS_BODY => {
                    let owner_is_interface =
                        ancestor.parent().map(|p| is_interface(&p)).unwrap_or(false);
                    if owner_is_interface {
                        Some(false)
                    } else {
                        Some(true)
                    }
                }
                SyntaxKind::KT_SOURCE_FILE => Some(false),
                SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_ANONYMOUS_FUN_EXPR => Some(false),
                _ => None,
            });
        if valid != Some(true) {
            out.push(Diagnostic::new(
                DiagnosticKind::KInitBlockInInvalidContext,
                node.text_range(),
            ));
        }
    }
}

#[cfg(test)]
pub(super) struct AbstractOrOpenModifierOnEnum;

#[cfg(test)]
impl SyntaxCheck for AbstractOrOpenModifierOnEnum {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KAbstractOrOpenModifierOnEnum]
    }

    fn name(&self) -> &'static str {
        "KAbstractOrOpenModifierOnEnum"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL {
            return;
        }
        if !is_enum_class(node) {
            return;
        }
        if let Some(range) = has_abstract_or_open(node) {
            out.push(Diagnostic::new(
                DiagnosticKind::KAbstractOrOpenModifierOnEnum,
                range,
            ));
        }
    }
}

#[cfg(test)]
pub(super) struct DataClassWithoutPrimaryConstructor;

#[cfg(test)]
impl SyntaxCheck for DataClassWithoutPrimaryConstructor {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KDataClassWithoutPrimaryConstructor]
    }

    fn name(&self) -> &'static str {
        "KDataClassWithoutPrimaryConstructor"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL {
            return;
        }
        if !is_data_class(node) {
            return;
        }
        if !has_primary_constructor_with_params(node) {
            out.push(Diagnostic::new(
                DiagnosticKind::KDataClassWithoutPrimaryConstructor,
                node.text_range(),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;

    use super::*;
    use crate::analysis::test_support::{check_kotlin, check_kotlin_with_version};

    #[test]
    fn data_class_recovery_reports_no_parameter_that_is_not_there() {
        // A stray control character leaves a place where no parameter starts.
        let diags = check_kotlin(
            "data class Point(val x: I\u{1d}nt, val y: Int)",
            DataClassInvalidParameter,
        );
        assert_eq!(diags.len(), 1);
        assert!(!diags[0].range.is_empty());
    }

    #[test]
    fn multiple_companion_objects_detected() {
        let diags = check_kotlin(
            "class Foo { companion object A {}; companion object B {} }",
            MultipleCompanionObjects,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KMultipleCompanionObjects);
    }

    #[test]
    fn single_companion_object_ok() {
        let diags = check_kotlin(
            "class Foo { companion object {} }",
            MultipleCompanionObjects,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn companion_at_file_level_invalid() {
        let diags = check_kotlin("companion object Foo {}", CompanionObjectInInvalidContext);
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::KCompanionObjectInInvalidContext
        );
    }

    #[test]
    fn companion_in_class_ok() {
        let diags = check_kotlin(
            "class C { companion object {} }",
            CompanionObjectInInvalidContext,
        );
        assert!(diags.is_empty());
    }

    // #334: companion objects in interfaces have been legal since Kotlin 1.0 —
    // no version gates this. Checked at the floor target and at a pre-1.3
    // target, since #227 originally (wrongly) gated this at 1.3.
    #[test]
    fn companion_in_interface_valid_at_floor_version() {
        let diags = check_kotlin_with_version(
            "interface I { companion object {} }",
            ObjectDeclCheck,
            vlie_common::TargetVersions {
                kotlin: vlie_common::KotlinVersion::new(1, 0),
                ..Default::default()
            },
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn companion_in_interface_valid_at_kotlin_1_3_and_above() {
        let diags = check_kotlin_with_version(
            "interface I { companion object {} }",
            ObjectDeclCheck,
            vlie_common::TargetVersions {
                kotlin: vlie_common::KotlinVersion::V1_3,
                ..Default::default()
            },
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn companion_in_class_ok_with_production_check() {
        let diags = check_kotlin("class C { companion object {} }", ObjectDeclCheck);
        assert!(diags.is_empty());
    }

    #[test]
    fn companion_at_file_level_invalid_with_production_check() {
        let diags = check_kotlin("companion object Foo {}", ObjectDeclCheck);
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::KCompanionObjectInInvalidContext
        );
    }

    #[test]
    fn init_in_interface_invalid() {
        let diags = check_kotlin("interface I { init {} }", InitBlockInInvalidContext);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KInitBlockInInvalidContext);
    }

    #[test]
    fn init_in_class_ok() {
        let diags = check_kotlin("class C { init {} }", InitBlockInInvalidContext);
        assert!(diags.is_empty());
    }

    #[test]
    fn init_in_anonymous_object_ok() {
        // Regression: K24001 false positive — init blocks are valid in anonymous object expressions
        let diags = check_kotlin(
            "fun f() { val x = object { init { println(\"created\") } } }",
            InitBlockContextCheck,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn abstract_on_enum_detected() {
        let diags = check_kotlin("abstract enum class E { A }", AbstractOrOpenModifierOnEnum);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KAbstractOrOpenModifierOnEnum);
    }

    #[test]
    fn enum_without_abstract_ok() {
        let diags = check_kotlin("enum class E { A }", AbstractOrOpenModifierOnEnum);
        assert!(diags.is_empty());
    }

    #[test]
    fn data_class_without_primary_constructor_detected() {
        let diags = check_kotlin("data class Foo {}", DataClassWithoutPrimaryConstructor);
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::KDataClassWithoutPrimaryConstructor
        );
    }

    #[test]
    fn data_class_with_primary_constructor_ok() {
        let diags = check_kotlin(
            "data class Foo(val x: Int)",
            DataClassWithoutPrimaryConstructor,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn constructor_in_object_detected() {
        let diags = check_kotlin("object O { constructor() }", ConstructorInObjectOrInterface);
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::KConstructorInObjectOrInterface
        );
    }

    #[test]
    fn constructor_in_interface_detected() {
        let diags = check_kotlin(
            "interface I { constructor() }",
            ConstructorInObjectOrInterface,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::KConstructorInObjectOrInterface
        );
    }

    #[test]
    fn secondary_constructor_in_class_ok() {
        let diags = check_kotlin(
            "class C { constructor(n: Int) }",
            ConstructorInObjectOrInterface,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn primary_constructor_in_interface_detected() {
        let diags = check_kotlin("interface I(val x: Int)", ConstructorInObjectOrInterface);
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::KConstructorInObjectOrInterface
        );
    }

    #[test]
    fn primary_constructor_in_object_detected() {
        let diags = check_kotlin("object O(x: Int)", ConstructorInObjectOrInterface);
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::KConstructorInObjectOrInterface
        );
    }

    #[test]
    fn class_primary_constructor_ok() {
        let diags = check_kotlin("class C(val x: Int)", ConstructorInObjectOrInterface);
        assert!(diags.is_empty());
    }

    #[test]
    fn interface_without_constructor_ok() {
        let diags = check_kotlin("interface I { fun f() }", ConstructorInObjectOrInterface);
        assert!(diags.is_empty());
    }

    #[test]
    fn data_class_vararg_parameter_detected() {
        let diags = check_kotlin(
            "data class Box(vararg val xs: Int)",
            DataClassInvalidParameter,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KDataClassInvalidParameter);
    }

    #[test]
    fn data_class_non_property_parameter_detected() {
        let diags = check_kotlin("data class Pair(x: Int, y: Int)", DataClassInvalidParameter);
        assert_eq!(diags.len(), 2);
        assert!(
            diags
                .iter()
                .all(|d| d.kind == DiagnosticKind::KDataClassInvalidParameter)
        );
    }

    #[test]
    fn data_class_all_properties_ok() {
        let diags = check_kotlin(
            "data class Point(val x: Int, var y: Int)",
            DataClassInvalidParameter,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn fun_interface_two_abstract_methods_detected() {
        let diags = check_kotlin(
            "fun interface F { fun a(); fun b() }",
            FunInterfaceInvalidMembers,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KFunInterfaceInvalidMembers);
    }

    #[test]
    fn fun_interface_zero_abstract_methods_detected() {
        let diags = check_kotlin(
            "fun interface F { fun a() { } }",
            FunInterfaceInvalidMembers,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KFunInterfaceInvalidMembers);
    }

    #[test]
    fn fun_interface_single_abstract_method_ok() {
        let diags = check_kotlin(
            "fun interface Parser { fun parse(s: String): Int }",
            FunInterfaceInvalidMembers,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn fun_interface_inheriting_sam_from_supertype_ok() {
        let diags = check_kotlin(
            "fun interface Base { fun run() }\nfun interface Sub : Base\nfun interface Fn : () -> Int",
            FunInterfaceInvalidMembers,
        );
        assert!(diags.is_empty(), "{diags:?}");
    }

    #[test]
    fn data_class_overloaded_copy_and_component_ok_while_conflicting_flagged() {
        let clean = check_kotlin(
            "data class E(val i: Int, val s: String) { fun copy() = E(i, s); fun component1(x: Int) = i + x }",
            DataClassOwnMemberConflict,
        );
        assert!(clean.is_empty(), "{clean:?}");

        let conflicting = check_kotlin(
            "data class E(val i: Int, val s: String) { fun copy(a: Int, b: String) = E(a, b); fun component1() = i }",
            DataClassOwnMemberConflict,
        );
        assert_eq!(conflicting.len(), 2, "{conflicting:?}");
    }

    #[test]
    fn value_class_init_block_ok_and_backing_field_flagged() {
        let clean = check_kotlin(
            "@JvmInline value class V(val x: Int) { init { println(x) } }",
            ValueClassInvalidMember,
        );
        assert!(clean.is_empty(), "{clean:?}");

        let bad = check_kotlin(
            "@JvmInline value class V(val x: Int) { val y = 1 }",
            ValueClassInvalidMember,
        );
        assert_eq!(bad.len(), 1, "{bad:?}");
    }

    #[test]
    fn enum_entry_matching_secondary_constructor_ok() {
        let clean = check_kotlin(
            "enum class Color(val rgb: Int) { BLACK(), RED(1); constructor() : this(0) }",
            EnumEntryConstructorArityMismatch,
        );
        assert!(clean.is_empty(), "{clean:?}");

        let bad = check_kotlin(
            "enum class Color(val rgb: Int) { BAD(1, 2); constructor() : this(0) }",
            EnumEntryConstructorArityMismatch,
        );
        assert_eq!(bad.len(), 1, "{bad:?}");
    }

    #[test]
    fn plain_interface_two_methods_ok() {
        // A non-`fun` interface may declare any number of abstract methods.
        let diags = check_kotlin(
            "interface I { fun a(); fun b() }",
            FunInterfaceInvalidMembers,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn enum_with_type_parameters_detected() {
        let diags = check_kotlin("enum class E<T> { A }", TypeParametersInEnum);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KTypeParametersInEnum);
    }

    #[test]
    fn enum_without_type_parameters_ok() {
        let diags = check_kotlin("enum class E { A }", TypeParametersInEnum);
        assert!(diags.is_empty());
    }

    #[test]
    fn generic_non_enum_class_ok() {
        // A regular generic class is fine — only enums are restricted.
        let diags = check_kotlin("class Box<T>(val x: T)", TypeParametersInEnum);
        assert!(diags.is_empty());
    }

    #[test]
    fn object_with_type_parameters_detected() {
        let diags = check_kotlin("object Registry<K, V>", TypeParametersInObject);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KTypeParametersInObject);
    }

    #[test]
    fn companion_object_with_type_parameters_detected() {
        let diags = check_kotlin(
            "class C { companion object Factory<T> }",
            TypeParametersInObject,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KTypeParametersInObject);
    }

    #[test]
    fn object_without_type_parameters_ok() {
        let diags = check_kotlin("object O { val x = 1 }", TypeParametersInObject);
        assert!(diags.is_empty());
    }

    #[test]
    fn generic_class_not_flagged_as_object() {
        let diags = check_kotlin("class Box<T>(val x: T)", TypeParametersInObject);
        assert!(diags.is_empty());
    }

    #[test]
    fn annotation_class_with_member_detected() {
        let diags = check_kotlin(
            "annotation class Tag { fun helper() {} }",
            AnnotationClassMember,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KAnnotationClassMember);
    }

    #[test]
    fn local_annotation_class_in_function_detected() {
        let diags = check_kotlin("fun f() { annotation class Local }", LocalAnnotationClass);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KLocalAnnotationClass);
    }

    #[test]
    fn local_annotation_class_in_lambda_detected() {
        let diags = check_kotlin(
            "val x = run { annotation class Local }",
            LocalAnnotationClass,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KLocalAnnotationClass);
    }

    #[test]
    fn top_level_annotation_class_ok() {
        let diags = check_kotlin("annotation class Tag", LocalAnnotationClass);
        assert!(diags.is_empty());
    }

    #[test]
    fn nested_annotation_class_member_ok() {
        // A nested annotation class in a class body is legal — no block ancestor.
        let diags = check_kotlin(
            "class Outer { annotation class Inner }",
            LocalAnnotationClass,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn local_value_class_in_function_detected() {
        let diags = check_kotlin(
            "fun f() { @JvmInline value class Local(val v: Int) }",
            LocalValueClass,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KLocalValueClass);
    }

    #[test]
    fn top_level_value_class_ok() {
        let diags = check_kotlin(
            "@JvmInline value class Wrapper(val v: Int)",
            LocalValueClass,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn nested_value_class_member_ok() {
        // A nested value class in a class body is legal — no block ancestor.
        let diags = check_kotlin(
            "class Outer { @JvmInline value class Inner(val v: Int) }",
            LocalValueClass,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn annotation_class_with_property_member_detected() {
        let diags = check_kotlin(
            "annotation class Tag { val extra: Int }",
            AnnotationClassMember,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KAnnotationClassMember);
    }

    #[test]
    fn annotation_class_with_only_constructor_params_ok() {
        let diags = check_kotlin(
            "annotation class Tag(val name: String)",
            AnnotationClassMember,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn regular_class_with_members_ok() {
        // Only annotation classes are restricted.
        let diags = check_kotlin("class C { fun helper() {} }", AnnotationClassMember);
        assert!(diags.is_empty());
    }

    #[test]
    fn annotation_class_with_supertype_detected() {
        let diags = check_kotlin(
            "interface Marker\nannotation class Tag : Marker",
            AnnotationClassSupertype,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KAnnotationClassSupertype);
    }

    #[test]
    fn annotation_class_without_supertype_ok() {
        let diags = check_kotlin(
            "annotation class Tag(val name: String)",
            AnnotationClassSupertype,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn regular_class_with_supertype_ok() {
        // Only annotation classes are restricted.
        let diags = check_kotlin(
            "interface Marker\nclass C : Marker",
            AnnotationClassSupertype,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn value_class_two_params_detected() {
        let diags = check_kotlin(
            "@JvmInline value class Wrapper(val a: Int, val b: Int)",
            ValueClassInvalidParameters,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KValueClassInvalidParameters);
    }

    #[test]
    fn value_class_var_param_detected() {
        let diags = check_kotlin("value class Id(var v: Int)", ValueClassInvalidParameters);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KValueClassInvalidParameters);
    }

    #[test]
    fn inline_class_non_property_param_detected() {
        let diags = check_kotlin("inline class A3(x: Int)", ValueClassInvalidParameters);
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(diags[0].kind, DiagnosticKind::KValueClassInvalidParameters);
    }

    #[test]
    fn inline_class_var_param_detected() {
        let diags = check_kotlin("inline class A4(var x: Int)", ValueClassInvalidParameters);
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(diags[0].kind, DiagnosticKind::KValueClassInvalidParameters);
    }

    #[test]
    fn value_and_inline_class_vararg_val_param_detected() {
        let inline_diags = check_kotlin(
            "inline class A7(vararg val x: Int)",
            ValueClassInvalidParameters,
        );
        assert_eq!(inline_diags.len(), 1, "{inline_diags:?}");
        assert_eq!(
            inline_diags[0].kind,
            DiagnosticKind::KValueClassInvalidParameters
        );

        let value_diags = check_kotlin(
            "@JvmInline value class V7(vararg val x: Int)",
            ValueClassInvalidParameters,
        );
        assert_eq!(value_diags.len(), 1, "{value_diags:?}");
        assert_eq!(
            value_diags[0].kind,
            DiagnosticKind::KValueClassInvalidParameters
        );
    }

    #[test]
    fn value_and_inline_class_open_val_param_detected() {
        let inline_diags = check_kotlin(
            "inline class A8(open val x: Int)",
            ValueClassInvalidParameters,
        );
        assert_eq!(inline_diags.len(), 1, "{inline_diags:?}");
        assert_eq!(
            inline_diags[0].kind,
            DiagnosticKind::KValueClassInvalidParameters
        );

        let value_diags = check_kotlin(
            "@JvmInline value class V8(open val x: Int)",
            ValueClassInvalidParameters,
        );
        assert_eq!(value_diags.len(), 1, "{value_diags:?}");
        assert_eq!(
            value_diags[0].kind,
            DiagnosticKind::KValueClassInvalidParameters
        );
    }

    #[test]
    fn value_class_single_val_param_ok() {
        let diags = check_kotlin("value class Id(val v: Int)", ValueClassInvalidParameters);
        assert!(diags.is_empty());
    }

    #[test]
    fn inline_class_wrong_param_count_detected() {
        for src in [
            "inline class A2()",
            "inline class A5(val x: Int, val y: Int)",
            "inline class A6(x: Int, val y: Int)",
        ] {
            let diags = check_kotlin(src, ValueClassInvalidParameters);
            assert_eq!(diags.len(), 1, "{src}: {diags:?}");
            assert_eq!(diags[0].kind, DiagnosticKind::KValueClassInvalidParameters);
        }
    }

    #[test]
    fn inline_class_valid_single_val_and_final_val_ok() {
        for src in [
            "inline class A0(val x: Int)",
            "inline class A9(final val x: Int)",
            "interface I { val x: Int }\n@JvmInline value class V(override val x: Int) : I",
        ] {
            let diags = check_kotlin(src, ValueClassInvalidParameters);
            assert!(diags.is_empty(), "{src}: {diags:?}");
        }
    }

    #[test]
    fn inline_class_inner_and_local_detected() {
        let inner_diags = check_kotlin(
            "class B1 { companion object { inner inline class C11(val x: Int) } inner inline class C21(val x: Int) }\nobject B2 { inner inline class C31(val x: Int) }",
            InnerValueClass,
        );
        assert_eq!(inner_diags.len(), 3, "{inner_diags:?}");
        assert!(
            inner_diags
                .iter()
                .all(|d| d.kind == DiagnosticKind::KInnerValueClass)
        );

        let local_diags =
            check_kotlin("fun foo() { inline class C4(val x: Int) }", LocalValueClass);
        assert_eq!(local_diags.len(), 1, "{local_diags:?}");
        assert_eq!(local_diags[0].kind, DiagnosticKind::KLocalValueClass);

        let nested_clean = check_kotlin(
            "class B1 { companion object { inline class C1(val x: Int) } inline class C2(val x: Int) }\nobject B2 { inline class C3(val x: Int) }",
            InnerValueClass,
        );
        assert!(nested_clean.is_empty(), "{nested_clean:?}");
    }

    #[test]
    fn inline_class_open_modifier_sibling_detected() {
        let diags = check_kotlin("open inline class D1(val x: Int)", ValueClassNotFinal);
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(diags[0].kind, DiagnosticKind::KValueClassNotFinal);
    }

    #[test]
    fn inline_enum_and_annotation_class_not_flagged_as_value_class() {
        for src in ["inline enum class EN { A }", "inline annotation class AN"] {
            let diags = check_kotlin(src, ValueClassInvalidParameters);
            assert!(diags.is_empty(), "{src}: {diags:?}");
        }
    }

    #[test]
    fn regular_class_two_params_ok() {
        // Only value classes are restricted.
        let diags = check_kotlin(
            "class Pair(val a: Int, val b: Int)",
            ValueClassInvalidParameters,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn enum_public_constructor_detected() {
        let diags = check_kotlin(
            "enum class E public constructor(val n: Int) { A(1) }",
            NonPrivateConstructorInEnum,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KNonPrivateConstructorInEnum);
    }

    #[test]
    fn enum_private_constructor_ok() {
        let diags = check_kotlin(
            "enum class E private constructor(val n: Int) { A(1) }",
            NonPrivateConstructorInEnum,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn enum_implicit_constructor_ok() {
        let diags = check_kotlin(
            "enum class E(val n: Int) { A(1) }",
            NonPrivateConstructorInEnum,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn non_enum_public_constructor_ok() {
        // A visibility modifier on a normal class constructor is fine.
        let diags = check_kotlin(
            "class C public constructor(val n: Int)",
            NonPrivateConstructorInEnum,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn sealed_public_constructor_detected() {
        let diags = check_kotlin(
            "sealed class S public constructor(val n: Int)",
            NonPrivateOrProtectedConstructorInSealed,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::KNonPrivateOrProtectedConstructorInSealed
        );
    }

    #[test]
    fn sealed_protected_constructor_ok() {
        // Unlike an enum, a sealed class permits a protected constructor.
        let diags = check_kotlin(
            "sealed class S protected constructor(val n: Int)",
            NonPrivateOrProtectedConstructorInSealed,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn sealed_private_constructor_ok() {
        let diags = check_kotlin(
            "sealed class S private constructor(val n: Int)",
            NonPrivateOrProtectedConstructorInSealed,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn non_sealed_public_constructor_ok() {
        let diags = check_kotlin(
            "class C public constructor(val n: Int)",
            NonPrivateOrProtectedConstructorInSealed,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn enum_super_delegation_detected() {
        let diags = check_kotlin(
            "enum class E(val n: Int) { A(1); constructor() : super() }",
            DelegationSuperCallInEnumConstructor,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::KDelegationSuperCallInEnumConstructor
        );
    }

    #[test]
    fn enum_this_delegation_ok() {
        let diags = check_kotlin(
            "enum class E(val n: Int) { A(1); constructor() : this(0) }",
            DelegationSuperCallInEnumConstructor,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn non_enum_super_delegation_ok() {
        let diags = check_kotlin(
            "open class B(val n: Int)\nclass D : B { constructor() : super(1) }",
            DelegationSuperCallInEnumConstructor,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn data_class_leading_zero_component_does_not_conflict() {
        let diags = check_kotlin(
            "data class D(val x: Int) { fun component01(): Int = x; fun component0(): Int = x }",
            DataClassOwnMemberConflict,
        );
        assert!(
            diags.is_empty(),
            "leading-zero component01 / component0 must not be treated as component1: {diags:?}"
        );
    }

    #[test]
    fn enum_without_primary_constructor_checks_secondary_and_implicit_arities() {
        let diags = check_kotlin(
            "enum class E { OK(1), BAD(1, 2), ALSO_BAD; constructor(x: Int) }",
            EnumEntryConstructorArityMismatch,
        );
        assert_eq!(
            diags.len(),
            2,
            "expected BAD and ALSO_BAD to be flagged: {diags:?}"
        );
        assert!(
            diags
                .iter()
                .all(|d| d.kind == DiagnosticKind::KEnumEntryConstructorArityMismatch)
        );

        let implicit = check_kotlin(
            "enum class Simple { OK, BAD(1) }",
            EnumEntryConstructorArityMismatch,
        );
        assert_eq!(
            implicit.len(),
            1,
            "expected BAD(1) on implicit 0-arg enum to be flagged: {implicit:?}"
        );
    }
}
