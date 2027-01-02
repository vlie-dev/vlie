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

mod annotation_class;
mod data_class;
mod enum_class;
mod fun_interface;
mod value_class;

pub(super) use annotation_class::{
    AnnotationClassMember, AnnotationClassSupertype, LocalAnnotationClass,
};
pub(super) use data_class::{DataClassInvalidParameter, DataClassOwnMemberConflict};
pub(super) use enum_class::{
    DelegationSuperCallInEnumConstructor, EnumEntryConstructorArityMismatch,
    NonPrivateConstructorInEnum, TypeParametersInEnum,
};
pub(super) use fun_interface::{
    FunInterfaceAbstractMethodWithDefaultValue, FunInterfaceAbstractMethodWithTypeParameters,
    FunInterfaceAbstractProperty, FunInterfaceInvalidMembers,
};
pub(super) use value_class::{
    InnerValueClass, LocalValueClass, ValueClassInvalidMember, ValueClassInvalidParameters,
    ValueClassNotFinal,
};

use smol_str::SmolStr;
use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use crate::is_interface;
use vlie_ast_kotlin::{HasPrimaryConstructor, KtClassDecl};
use vlie_syntax::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use vlie_syntax::parser::{AstNode, SyntaxNode};

/// The text range of the first identifier token in `node`'s modifier lists
/// whose text matches `predicate`.
fn modifier_token_range(
    node: &SyntaxNode,
    mut predicate: impl FnMut(&str) -> bool,
) -> Option<rowan::TextRange> {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .flat_map(|ml| ml.children_with_tokens())
        .filter_map(rowan::NodeOrToken::into_token)
        .find(|t| t.kind() == SyntaxKind::IDENT && predicate(t.text()))
        .map(|t| t.text_range())
}

/// Returns true if `node` carries the soft-keyword modifier `keyword`.
fn has_modifier(node: &SyntaxNode, keyword: &str) -> bool {
    modifier_token_range(node, |text| text == keyword).is_some()
}

/// Returns true if `node` is a companion object declaration.
/// The parser emits `KT_OBJECT_DECL` with `companion` in its `KT_MODIFIER_LIST`.
fn is_companion_object(node: &SyntaxNode) -> bool {
    node.kind() == SyntaxKind::KT_OBJECT_DECL && has_modifier(node, "companion")
}

/// Returns true if `node` (a `KT_CLASS_DECL`) has `enum` in its modifier list.
fn is_enum_class(node: &SyntaxNode) -> bool {
    has_modifier(node, "enum")
}

/// Returns the text range of the `abstract` or `open` token in the modifier list, if present.
fn has_abstract_or_open(node: &SyntaxNode) -> Option<rowan::TextRange> {
    modifier_token_range(node, |text| matches!(text, "abstract" | "open"))
}

/// Returns true if `node` (a `KT_CLASS_DECL`) has `data` in its modifier list.
fn is_data_class(node: &SyntaxNode) -> bool {
    has_modifier(node, "data")
}

/// Returns true if `node` (a `KT_CLASS_DECL`) has `annotation` in its modifier list.
fn is_annotation_class(node: &SyntaxNode) -> bool {
    has_modifier(node, "annotation")
}

/// Returns true if `node` (a `KT_CLASS_DECL`) has the `value` or legacy `inline`
/// soft keyword in its modifier list and is a plain class (not an interface,
/// enum class, or annotation class).
fn is_value_class(node: &SyntaxNode) -> bool {
    !is_interface(node)
        && !is_enum_class(node)
        && !is_annotation_class(node)
        && modifier_token_range(node, |text| matches!(text, "value" | "inline")).is_some()
}

/// Returns true if `param` carries the `vararg` soft keyword in its modifier list.
fn param_is_vararg(param: &SyntaxNode) -> bool {
    has_modifier(param, "vararg")
}

/// Returns true if `node` sits inside an executable scope — a statement block
/// or a lambda body — rather than at top level or a class/object/interface body.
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
        .filter_map(rowan::NodeOrToken::into_token)
        .find(|t| t.kind() == SyntaxKind::IDENT)?;
    Some((SmolStr::new(ident.text()), name_node.text_range()))
}

/// The `IDENT` range of a declaration's `KT_NAME` child (for precise reporting),
/// falling back to the whole node's range.
fn name_range(node: &SyntaxNode) -> rowan::TextRange {
    node.children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME)
        .and_then(|name| {
            name.children_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| t.text_range())
        })
        .unwrap_or_else(|| node.text_range())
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
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if !is_companion_object(node) {
            return;
        }
        // A companion object is valid directly inside a class or an interface body
        // (legal since Kotlin 1.0) — invalid everywhere else (top-level, inside a
        // function, inside an object, etc.).
        let enclosing_class = node
            .parent()
            .filter(|parent| parent.kind() == SyntaxKind::KT_CLASS_BODY)
            .and_then(|parent| parent.parent())
            .filter(|grandparent| grandparent.kind() == SyntaxKind::KT_CLASS_DECL);
        if enclosing_class.is_none() {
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
                .filter_map(rowan::NodeOrToken::into_token)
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

/// K24004 — a class that initializes a supertype in its supertype list while
/// having no primary constructor, only secondary ones.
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
        if node.kind() != SyntaxKind::KT_CLASS_DECL || is_interface(node) {
            return;
        }
        if node
            .children()
            .any(|c| c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
        {
            return;
        }
        let has_secondary = node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
            .flat_map(|body| body.children())
            .any(|c| c.kind() == SyntaxKind::KT_SECONDARY_CONSTRUCTOR);
        if !has_secondary {
            return;
        }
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
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !has_modifier(node, "sealed") {
            return;
        }
        for c in node.children().filter(|c| {
            c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR || c.kind() == SyntaxKind::KT_CLASS_BODY
        }) {
            if c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR {
                if let Some(range) =
                    modifier_token_range(&c, |text| matches!(text, "public" | "internal"))
                {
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
                    if let Some(range) = modifier_token_range(&secondary, |text| {
                        matches!(text, "public" | "internal")
                    }) {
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
        for companion in node.children().filter(is_companion_object) {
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
